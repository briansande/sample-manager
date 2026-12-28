//! Upload: copying the Samples of a Crate, or of every Crate, into the Managed
//! Folder on the Card, `/LIB/<Crate>/<SOUND TYPE>/`, under short Card names, and
//! recording each file in the Record file. Upload only ever adds: it never
//! overwrites, moves or erases a file, and writes nothing outside `/LIB`.
//!
//! Each Crate's folder is complete by itself, so what is already there is asked
//! of that folder alone. A Sample's path in it is decided here, once (ADR 0001):
//! a Sample the folder holds is skipped, and one recorded there but missing goes
//! back to its recorded path.

use crate::card_namer::{crate_folder_name, Ending, FolderNames};
use crate::card_record::{
    card_key, is_record_file, on_card, CardRecord, RecordWriter, RecordedFile, MANAGED_FOLDER,
};
use crate::card_view::managed_files;
use crate::crates::{fix_folders, folders_in_use, name_and_folder, release_new_folders};
use crate::joined::{self, Note};
use crate::{Core, CrateSample, Error, Result, SoundType};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

/// How many files are copied before they are recorded and put in their folders
/// together. More is faster on a slow Card, but an Upload cut short has to copy
/// the unfinished batch again.
const BATCH: usize = 25;

/// What an Upload will do, worked out before anything is written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UploadPlan {
    /// What each Crate's folder gets, in the order the Crates are copied.
    pub crates: Vec<CratePlan>,
    /// Card space the Upload takes: each file rounded up to whole clusters,
    /// plus new folders and the Record file.
    pub bytes_needed: u64,
    /// Free space on the Card now.
    pub free_bytes: u64,
}

/// One Crate's part of an [`UploadPlan`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CratePlan {
    pub crate_id: i64,
    pub crate_name: String,
    /// The Crate's folder inside the Managed Folder.
    pub folder: String,
    /// The files to copy, in Sample id order.
    pub files: Vec<PlannedFile>,
    /// Identities of the Samples already in the Crate's folder, which are left alone.
    pub skipped: Vec<String>,
    /// Identities of Crate members the last Rescan did not find, which cannot
    /// be Uploaded.
    pub not_in_library: Vec<String>,
}

impl CratePlan {
    /// Whether the Crate has, or will have, anything in its folder. One that
    /// has not takes no folder.
    fn uses_folder(&self) -> bool {
        !(self.files.is_empty() && self.skipped.is_empty())
    }
}

impl UploadPlan {
    fn fits(&self) -> bool {
        self.bytes_needed <= self.free_bytes
    }

    fn files(&self) -> impl Iterator<Item = &PlannedFile> {
        self.crates.iter().flat_map(|c| &c.files)
    }

    fn preview(&self) -> UploadPreview {
        UploadPreview {
            folder: None,
            crates: self.crates.iter().filter(|c| c.uses_folder()).count(),
            to_copy: self.files().count(),
            skipped: self.crates.iter().map(|c| c.skipped.len()).sum(),
            not_in_library: self.crates.iter().map(|c| c.not_in_library.len()).sum(),
            bytes_needed: self.bytes_needed,
            free_bytes: self.free_bytes,
            fits: self.fits(),
        }
    }
}

/// An [`UploadPlan`] in figures, for the user to confirm.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UploadPreview {
    /// The Crate's folder inside the Managed Folder; `None` for every Crate at once.
    pub folder: Option<String>,
    /// Crates with Samples in the Library to put on the Card, or there already.
    pub crates: usize,
    /// Files to copy: a Sample counts once for each Crate's folder it goes in.
    pub to_copy: usize,
    /// Files already in their Crate's folder, counted the same way.
    pub skipped: usize,
    /// Crate members the last Rescan did not find, which cannot be copied,
    /// counted the same way.
    pub not_in_library: usize,
    pub bytes_needed: u64,
    pub free_bytes: u64,
    pub fits: bool,
}

/// One file an Upload will copy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PlannedFile {
    /// The Sample's identity.
    pub sample_id: String,
    /// Library-relative path of the Version to copy: the Sample's chosen one.
    pub version_path: String,
    /// Where it goes, from the Card root, e.g. `/LIB/Techno Kit/KICK/808 Kick 01.wav`.
    pub card_path: String,
    /// File size in bytes; about that for a joined Multisample.
    pub size: u64,
    /// Whether it is a whole Multisample joined into one file, `sample_id` being
    /// its stand-in note.
    pub joined: bool,
}

/// How far an Upload has got, reported after each file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UploadProgress {
    /// The Crate being copied now, or the last one once every file is done.
    pub crate_name: String,
    /// Files copied (or failed) so far.
    pub files_done: usize,
    /// Files the Upload copies in all.
    pub files_total: usize,
    /// Bytes of the files done so far.
    pub bytes_done: u64,
    /// Bytes of every file the Upload copies.
    pub bytes_total: u64,
}

/// What an Upload did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UploadSummary {
    /// The files copied onto the Card, Crate by Crate in Sample id order.
    pub added: Vec<UploadedFile>,
    /// Identities of the Samples already in their Crate's folder, once for each.
    pub skipped: Vec<String>,
    /// Samples that could not be put on the Card, and why.
    pub failed: Vec<FailedUpload>,
    /// Whether the user stopped it before every file was copied.
    pub cancelled: bool,
}

/// A file an Upload put on the Card.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UploadedFile {
    /// The Sample's identity.
    pub sample_id: String,
    /// From the Card root, e.g. `/LIB/Techno Kit/KICK/808 Kick 01.wav`.
    pub card_path: String,
    /// Whether it is a joined Multisample, which the M8 must slice.
    pub joined: bool,
}

/// A Sample an Upload could not put on the Card.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FailedUpload {
    /// The Crate it was to be Uploaded in.
    pub crate_name: String,
    /// The Sample's identity.
    pub sample_id: String,
    /// What went wrong, for the user.
    pub reason: String,
}

/// An Upload ready to copy: start it with [`Core::start_upload`] or
/// [`Core::start_upload_all`], which have already checked that it fits,
/// [`UploadJob::run`] it, then hand what that gives to [`Core::finish_upload`].
/// It needs nothing from the core while it copies, so other commands can run.
pub struct UploadJob {
    plan: UploadPlan,
    card_root: PathBuf,
    /// What each planned file is made from, in plan order.
    sources: Vec<Source>,
    batch: usize,
}

/// What a file on the Card is made from, by full paths on the PC.
enum Source {
    /// Copied byte-for-byte.
    Version(PathBuf),
    /// Joined from the notes of a Multisample.
    Notes(Vec<Note<PathBuf>>),
}

impl Source {
    fn write(&self, to: &mut BufWriter<&File>) -> std::io::Result<()> {
        match self {
            Source::Version(path) => std::io::copy(&mut File::open(path)?, to).map(|_| ()),
            Source::Notes(notes) => joined::write(notes, to),
        }
    }
}

/// An Upload that has stopped copying, for [`Core::finish_upload`].
#[must_use]
pub struct EndedUpload {
    result: Result<UploadSummary>,
    /// Crates with none of their Samples in their folder.
    nothing_there: HashSet<i64>,
}

/// What is on the Card as an Upload is planned, and what the Crates planned so
/// far will add to it.
struct Planning {
    card_root: PathBuf,
    on_disk: HashMap<String, (String, u64)>,
    record: CardRecord,
    names: CardNames,
    folders: Vec<String>,
    sources: Vec<Source>,
}

impl Core {
    /// Work out a Crate's Upload without writing anything: which Samples are
    /// copied where, which are already in its folder, and the space it takes. The
    /// Card must be chosen and plugged in.
    pub fn plan_upload(&self, crate_id: i64) -> Result<UploadPlan> {
        Ok(self.upload_job(&[crate_id])?.plan)
    }

    /// [`Core::plan_upload`] in figures.
    pub fn preview_upload(&self, crate_id: i64) -> Result<UploadPreview> {
        let plan = self.plan_upload(crate_id)?;
        Ok(UploadPreview {
            folder: Some(plan.crates[0].folder.clone()),
            ..plan.preview()
        })
    }

    /// [`Core::preview_upload`] for every Crate at once.
    pub fn preview_upload_all(&self) -> Result<UploadPreview> {
        Ok(self.upload_job(&self.every_crate()?)?.plan.preview())
    }

    /// Plan an Upload, make sure it fits, and fix the Crate's folder: before the
    /// first copy, so that no crash can leave files in a folder the Crate forgot.
    /// Refused, before anything is written, if the Card has too little free space.
    pub fn start_upload(&self, crate_id: i64) -> Result<UploadJob> {
        self.start(&[crate_id])
    }

    /// [`Core::start_upload`] for every Crate, each into its own folder, as
    /// Uploading them one by one in name order would. Refused if they don't all fit.
    pub fn start_upload_all(&self) -> Result<UploadJob> {
        self.start(&self.every_crate()?)
    }

    fn start(&self, crate_ids: &[i64]) -> Result<UploadJob> {
        let job = self.upload_job(crate_ids)?;
        if !job.plan.fits() {
            return Err(Error::CardFull {
                needed: job.plan.bytes_needed,
                free: job.plan.free_bytes,
            });
        }
        let tx = self.catalog.conn.unchecked_transaction()?;
        let users = job.plan.crates.iter().filter(|c| c.uses_folder());
        fix_folders(&tx, users.map(|c| (c.crate_id, c.folder.as_str())))?;
        tx.commit()?;
        Ok(job)
    }

    /// End an Upload: a Crate whose folder it fixed but that got nothing there
    /// has none again, so the name it has at its next Upload decides.
    pub fn finish_upload(&self, ended: EndedUpload) -> Result<UploadSummary> {
        // If this fails the folders stay fixed, which is safe, and what was
        // copied matters more to the user.
        let _ = release_new_folders(&self.catalog.conn, &ended.nothing_there);
        ended.result
    }

    /// Upload a Crate to the Card: [`Core::start_upload`], run it and finish it.
    pub fn upload(&self, crate_id: i64) -> Result<UploadSummary> {
        self.finish_upload(self.start_upload(crate_id)?.run(|_| {}))
    }

    fn every_crate(&self) -> Result<Vec<i64>> {
        Ok(self.list_crates()?.iter().map(|c| c.id).collect())
    }

    /// The Crate's folder inside the Managed Folder: the one fixed at its first
    /// Upload, or else the one that would get. A folder left by a Crate that is
    /// gone is free again, so a Crate whose folder a Restore or a lost Catalog
    /// forgot carries on in it.
    pub(crate) fn crate_folder(&self, crate_id: i64, card_root: &Path) -> Result<String> {
        self.crate_folder_beside(&[], crate_id, card_root)
    }

    /// [`Core::crate_folder`], when other Crates are about to get the folders `planned`.
    fn crate_folder_beside(
        &self,
        planned: &[String],
        crate_id: i64,
        card_root: &Path,
    ) -> Result<String> {
        let (name, folder) = name_and_folder(&self.catalog.conn, crate_id)?;
        if let Some(folder) = folder {
            return Ok(folder);
        }
        let in_use: HashSet<String> = folders_in_use(&self.catalog.conn)?
            .iter()
            .chain(planned)
            .map(|f| card_key(f))
            .collect();
        let free = |folder: &String| {
            let path = format!("/{MANAGED_FOLDER}/{folder}");
            !in_use.contains(&card_key(folder))
                && !is_record_file(&path)
                && !on_card(card_root, &path).is_file()
        };
        Ok(std::iter::once(crate_folder_name(&name, ""))
            .chain((2..).map(|n| crate_folder_name(&name, &format!("-{n}"))))
            .find(free)
            .expect("some number is free"))
    }

    fn upload_job(&self, crate_ids: &[i64]) -> Result<UploadJob> {
        let card = self.plugged_in_card()?;
        // One transaction for all the reads below; each on its own locks the file anew.
        let _reads = self.catalog.conn.unchecked_transaction()?;
        let on_disk = managed_files(&card.root)?;
        let record = CardRecord::read(&card.root)?;
        let taken = record.files.iter().map(|f| card_key(&f.card_path));
        let mut planning = Planning {
            names: CardNames::new(on_disk.keys().cloned().chain(taken)),
            card_root: card.root,
            on_disk,
            record,
            folders: Vec::new(),
            sources: Vec::new(),
        };
        let crates = crate_ids
            .iter()
            .map(|id| self.plan_crate(*id, &mut planning))
            .collect::<Result<Vec<_>>>()?;
        let mut plan = UploadPlan {
            crates,
            bytes_needed: 0,
            free_bytes: card.free_bytes,
        };
        let to_copy = plan.files().count();
        if to_copy > 0 {
            let cluster = card.cluster_size.max(1);
            let clusters: u64 = plan.files().map(|f| f.size.div_ceil(cluster)).sum();
            let folders = new_folders(&planning.card_root, plan.files()) as u64;
            plan.bytes_needed = (clusters + folders) * cluster
                + CardRecord::space_to_add(&planning.card_root, to_copy, cluster);
        }
        Ok(UploadJob {
            plan,
            card_root: planning.card_root,
            sources: planning.sources,
            batch: BATCH,
        })
    }

    fn plan_crate(&self, crate_id: i64, planning: &mut Planning) -> Result<CratePlan> {
        let members = self.crate_samples(crate_id)?;
        let (crate_name, _) = name_and_folder(&self.catalog.conn, crate_id)?;
        let folder = self.crate_folder_beside(&planning.folders, crate_id, &planning.card_root)?;
        let recorded = planning.record.in_crate_folder(&folder);
        let mut files = Vec::new();
        let mut skipped = Vec::new();
        let mut not_in_library = Vec::new();
        for CrateSample { id, sample } in members {
            let Some(row) = sample else {
                not_in_library.push(id);
                continue;
            };
            let joined = self.catalog.stand_in(&id)?.is_some();
            let recorded = recorded.get(&(id.as_str(), joined));
            let in_folder =
                recorded.is_some_and(|f| planning.on_disk.contains_key(&card_key(&f.card_path)));
            if in_folder {
                skipped.push(id);
                continue;
            }
            let card_path = match recorded {
                Some(missing) => missing.card_path.clone(),
                None => {
                    let (inferred, chosen) = self.catalog.sound_type_choice(&id)?;
                    let sound_type = chosen.unwrap_or(inferred);
                    let note = self.catalog.note_name(&id)?;
                    let (name, folder_bpm) = self.catalog.original_name(&id)?;
                    let ending = match (&note, sound_type) {
                        (Some(note), _) if joined => Ending::Joined(note),
                        (Some(note), _) => Ending::Note(note),
                        (None, SoundType::Loop) => Ending::Bpm {
                            in_folder: folder_bpm.as_deref(),
                        },
                        (None, _) => Ending::AsNamed,
                    };
                    let names = &mut planning.names;
                    names.claim(&folder, sound_type, &row.pack, &name, ending)
                }
            };
            let (source, size) = if joined {
                self.joined_source(&id)?
            } else {
                let path = self.original_path(&row.path)?;
                (Source::Version(path), self.catalog.version_size(&row.path)?)
            };
            planning.sources.push(source);
            files.push(PlannedFile {
                size,
                joined,
                sample_id: id,
                version_path: row.path,
                card_path,
            });
        }
        let plan = CratePlan {
            crate_id,
            crate_name,
            folder,
            files,
            skipped,
            not_in_library,
        };
        if plan.uses_folder() {
            planning.folders.push(plan.folder.clone());
        }
        Ok(plan)
    }

    /// What the joined file of the Multisample `stand_in` stands for is made
    /// from, and about how large it will be.
    fn joined_source(&self, stand_in: &str) -> Result<(Source, u64)> {
        let mut sizes = Vec::new();
        let mut notes = Vec::new();
        for (pitch, path, size) in self.catalog.joined_versions(stand_in)? {
            sizes.push(Note { pitch, audio: size });
            let audio = self.original_path(&path)?;
            notes.push(Note { pitch, audio });
        }
        Ok((Source::Notes(notes), joined::estimated_size(&sizes)))
    }
}

impl UploadJob {
    /// What this Upload will do.
    pub fn plan(&self) -> &UploadPlan {
        &self.plan
    }

    /// Put files in their folders this many at a time.
    pub fn in_batches_of(mut self, files: usize) -> Self {
        self.batch = files;
        self
    }

    /// Copy each planned file byte-for-byte, or join a Multisample's, recording it on the Card as it
    /// goes, and reporting progress after each. A file that cannot be copied is
    /// reported as failed and the rest carry on. An existing file is never
    /// overwritten.
    pub fn run(self, progress: impl FnMut(UploadProgress)) -> EndedUpload {
        self.run_until(progress, || false)
    }

    /// [`UploadJob::run`], stopping before the next file once `cancelled` says so.
    pub fn run_until(
        self,
        progress: impl FnMut(UploadProgress),
        cancelled: impl Fn() -> bool,
    ) -> EndedUpload {
        let crates = self.plan.crates.iter();
        let mut nothing_there = crates
            .filter(|c| c.skipped.is_empty())
            .map(|c| c.crate_id)
            .collect();
        EndedUpload {
            result: self.copy(progress, cancelled, &mut nothing_there),
            nothing_there,
        }
    }

    /// Copy the files, taking each Crate that gets one out of `nothing_there`.
    fn copy(
        self,
        mut progress: impl FnMut(UploadProgress),
        cancelled: impl Fn() -> bool,
        nothing_there: &mut HashSet<i64>,
    ) -> Result<UploadSummary> {
        let mut summary = UploadSummary {
            added: Vec::new(),
            skipped: Vec::new(),
            failed: Vec::new(),
            cancelled: false,
        };
        let mut done = UploadProgress {
            crate_name: String::new(),
            files_done: 0,
            files_total: self.plan.files().count(),
            bytes_done: 0,
            bytes_total: self.plan.files().map(|f| f.size).sum(),
        };
        let mut files = Vec::with_capacity(done.files_total);
        for c in self.plan.crates {
            summary.skipped.extend(c.skipped);
            let missing = c.not_in_library.into_iter().map(|sample_id| FailedUpload {
                crate_name: c.crate_name.clone(),
                sample_id,
                reason: "not found in the Library at the last Rescan".to_string(),
            });
            summary.failed.extend(missing);
            let name = c.crate_name;
            files.extend(c.files.into_iter().map(|f| (c.crate_id, name.clone(), f)));
        }
        if files.is_empty() {
            return Ok(summary);
        }
        let mut writer = RecordWriter::start(&self.card_root)?;
        let mut files = files.into_iter().zip(&self.sources).peekable();
        // The files copied but not in their folders yet.
        let mut waiting: Vec<(i64, String, UploadedFile)> = Vec::new();
        let mut put_in_place = |writer: &mut RecordWriter,
                                waiting: &mut Vec<(i64, String, UploadedFile)>,
                                summary: &mut UploadSummary| {
            let results = writer.put_in_place();
            for ((crate_id, crate_name, file), result) in waiting.drain(..).zip(results) {
                match result {
                    Ok(()) => {
                        nothing_there.remove(&crate_id);
                        summary.added.push(file);
                    }
                    Err(e) => summary.failed.push(FailedUpload {
                        crate_name,
                        sample_id: file.sample_id,
                        reason: e.to_string(),
                    }),
                }
            }
        };
        while let Some(((crate_id, crate_name, file), source)) = files.next() {
            if cancelled() {
                summary.cancelled = true;
                break;
            }
            let size = file.size;
            let recorded = RecordedFile {
                card_path: file.card_path.clone(),
                sample_id: file.sample_id.clone(),
                version_path: file.version_path,
                size,
                joined: file.joined,
                uploaded_at: std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_secs()),
            };
            done.crate_name = match files.peek() {
                Some(((_, next, _), _)) => next.clone(),
                None => crate_name.clone(),
            };
            match writer.write(recorded, |to| source.write(to)) {
                Ok(()) => {
                    let uploaded = UploadedFile {
                        sample_id: file.sample_id,
                        card_path: file.card_path,
                        joined: file.joined,
                    };
                    waiting.push((crate_id, crate_name, uploaded));
                }
                Err(e) => summary.failed.push(FailedUpload {
                    crate_name,
                    sample_id: file.sample_id,
                    reason: e.to_string(),
                }),
            }
            // A joined file is large: too much to copy again after a crash.
            if file.joined || writer.waiting() >= self.batch || files.peek().is_none() {
                put_in_place(&mut writer, &mut waiting, &mut summary);
            }
            done.files_done += 1;
            done.bytes_done += size;
            progress(done.clone());
        }
        put_in_place(&mut writer, &mut waiting, &mut summary);
        writer.finish();
        Ok(summary)
    }
}

/// The file names in use in each folder of the Managed Folder: on the Card,
/// recorded, or claimed by this Upload.
struct CardNames {
    /// By the [`card_key`] of the folder's Card path.
    folders: HashMap<String, FolderNames>,
}

impl CardNames {
    fn new(card_paths: impl Iterator<Item = String>) -> Self {
        let mut folders: HashMap<String, FolderNames> = HashMap::new();
        for path in card_paths {
            if let Some((folder, name)) = path.rsplit_once('/') {
                folders.entry(folder.to_string()).or_default().take(name);
            }
        }
        CardNames { folders }
    }

    /// A free Card path in a Crate's folder for `sound_type`, claimed for a Sample.
    fn claim(
        &mut self,
        crate_folder: &str,
        sound_type: SoundType,
        pack: &str,
        sample_name: &str,
        ending: Ending,
    ) -> String {
        let folder = format!("/{MANAGED_FOLDER}/{crate_folder}/{}", sound_type.as_str());
        let names = self.folders.entry(card_key(&folder)).or_default();
        let name = names.claim(pack, sample_name, ending);
        format!("{folder}/{name}")
    }
}

/// How many folders the planned files need that are not on the Card yet.
fn new_folders<'a>(card_root: &Path, files: impl Iterator<Item = &'a PlannedFile>) -> usize {
    let holding: HashSet<String> = files
        .filter_map(|f| f.card_path.rsplit_once('/'))
        .map(|(folder, _)| card_key(folder))
        .collect();
    let mut new: HashSet<PathBuf> = HashSet::new();
    for card_folder in holding {
        let mut folder = on_card(card_root, &card_folder);
        while folder != card_root && !folder.exists() {
            new.insert(folder.clone());
            folder.pop();
        }
    }
    new.len()
}
