//! Upload: copying chosen Samples (the checked ones, a whole Crate or a whole
//! Pack-group) into the Managed Folder on the Card, `/LIB/<SOUND TYPE>/`, under
//! short Card names, and recording each file in the Record file. Upload only
//! ever adds: it never overwrites, moves or erases a file, and writes nothing
//! outside `/LIB`.
//!
//! A Sample's Card path is decided here, once (ADR 0001): a Sample already on
//! the Card is skipped, and one recorded but missing goes back to its recorded
//! path.

use crate::card_namer::FolderNames;
use crate::card_record::{on_card, CardRecord, RecordWriter, RecordedFile, MANAGED_FOLDER};
use crate::card_view::managed_files;
use crate::{Core, Error, Result, SoundType};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

/// Which Samples an Upload takes.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum UploadSource {
    /// The checked Samples.
    Checked,
    /// Every Sample in a Crate.
    Crate { crate_id: i64 },
    /// Every Sample of the Pack-group at this path (see
    /// [`PackGroup::path`](crate::PackGroup::path)), but those of the Sound
    /// Types to leave out.
    Pack {
        pack_group: String,
        #[serde(default)]
        leave_out: Vec<SoundType>,
    },
}

/// What an Upload will do, worked out before anything is written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UploadPlan {
    /// The files to copy, in Sample id order.
    pub files: Vec<PlannedFile>,
    /// Identities of the Samples already on the Card, which are left alone.
    pub skipped: Vec<String>,
    /// Identities of Crate members the last Rescan did not find, which cannot
    /// be Uploaded.
    pub not_in_library: Vec<String>,
    /// Card space the Upload takes: each file rounded up to whole clusters,
    /// plus new folders and the Record file.
    pub bytes_needed: u64,
    /// Free space on the Card now.
    pub free_bytes: u64,
    /// Every Sound Type among the Samples asked for, in the fixed list's order,
    /// those left out included.
    pub sound_types: Vec<SoundTypeCount>,
}

impl UploadPlan {
    fn fits(&self) -> bool {
        self.bytes_needed <= self.free_bytes
    }
}

/// How many Samples of a Sound Type an Upload would copy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SoundTypeCount {
    pub sound_type: SoundType,
    /// Not counting those already on the Card.
    pub to_copy: usize,
}

/// An [`UploadPlan`] in figures, for the user to confirm.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UploadPreview {
    pub to_copy: usize,
    /// Samples already on the Card.
    pub skipped: usize,
    pub bytes_needed: u64,
    pub free_bytes: u64,
    pub fits: bool,
    pub sound_types: Vec<SoundTypeCount>,
}

/// One file an Upload will copy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PlannedFile {
    /// The Sample's identity.
    pub sample_id: String,
    /// Library-relative path of the Version to copy: the Sample's chosen one.
    pub version_path: String,
    /// Where it goes, from the Card root, e.g. `/LIB/KICK/808 Kick 01.wav`.
    pub card_path: String,
    /// File size in bytes.
    pub size: u64,
}

/// How far an Upload has got, reported after each file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UploadProgress {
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
    /// The files copied onto the Card, in Sample id order.
    pub added: Vec<UploadedFile>,
    /// Identities of the Samples already on the Card.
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
    /// From the Card root, e.g. `/LIB/KICK/808 Kick 01.wav`.
    pub card_path: String,
}

/// A Sample an Upload could not put on the Card.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FailedUpload {
    /// The Sample's identity.
    pub sample_id: String,
    /// What went wrong, for the user.
    pub reason: String,
}

/// An Upload ready to copy: start it with [`Core::start_upload`], which has
/// already checked that it fits, then [`UploadJob::run`] it. It needs nothing
/// more from the core, so other commands can run while it copies.
pub struct UploadJob {
    plan: UploadPlan,
    card_root: PathBuf,
    /// The full path on the PC of each planned file's Version, in plan order.
    sources: Vec<PathBuf>,
}

impl Core {
    /// Work out an Upload without writing anything: which Samples are copied
    /// where, which are already on the Card, and the space it takes. The Card
    /// must be chosen and plugged in.
    pub fn plan_upload(&self, source: &UploadSource) -> Result<UploadPlan> {
        Ok(self.upload_job(source)?.plan)
    }

    /// [`Core::plan_upload`] in figures.
    pub fn preview_upload(&self, source: &UploadSource) -> Result<UploadPreview> {
        let plan = self.plan_upload(source)?;
        Ok(UploadPreview {
            to_copy: plan.files.len(),
            skipped: plan.skipped.len(),
            bytes_needed: plan.bytes_needed,
            free_bytes: plan.free_bytes,
            fits: plan.fits(),
            sound_types: plan.sound_types,
        })
    }

    /// Plan an Upload and make sure it fits. Refused, before anything is
    /// written, if the Card has too little free space.
    pub fn start_upload(&self, source: &UploadSource) -> Result<UploadJob> {
        let job = self.upload_job(source)?;
        if !job.plan.fits() {
            return Err(Error::CardFull {
                needed: job.plan.bytes_needed,
                free: job.plan.free_bytes,
            });
        }
        Ok(job)
    }

    /// Upload the Samples of `source` to the Card: [`Core::start_upload`], then run it.
    pub fn upload(&self, source: &UploadSource) -> Result<UploadSummary> {
        self.start_upload(source)?.run(|_| {})
    }

    fn upload_job(&self, source: &UploadSource) -> Result<UploadJob> {
        let card = self.plugged_in_card()?;
        // One transaction for all the reads below; each on its own locks the file anew.
        let _reads = self.catalog.conn.unchecked_transaction()?;
        let mut leave_out: &[SoundType] = &[];
        let (sample_ids, not_in_library) = match source {
            UploadSource::Checked => (self.checked_samples()?, Vec::new()),
            UploadSource::Crate { crate_id } => {
                let (found, missing): (Vec<_>, Vec<_>) = self
                    .crate_samples(*crate_id)?
                    .into_iter()
                    .partition(|m| m.sample.is_some());
                (
                    found.into_iter().map(|m| m.id).collect(),
                    missing.into_iter().map(|m| m.id).collect(),
                )
            }
            UploadSource::Pack {
                pack_group,
                leave_out: types,
            } => {
                leave_out = types;
                (self.pack_group_samples(pack_group)?, Vec::new())
            }
        };
        let on_disk = managed_files(&card.root)?;
        let record = CardRecord::read(&card.root)?;
        let recorded = record.by_sample();
        let cluster = card.cluster_size.max(1);

        let mut files = Vec::new();
        let mut sources = Vec::new();
        let mut skipped = Vec::new();
        let mut to_copy: BTreeMap<SoundType, usize> = BTreeMap::new();
        let taken = record.files.iter().map(|f| f.card_path.to_lowercase());
        let mut names = CardNames::new(on_disk.keys().cloned().chain(taken));
        for id in sample_ids {
            let (inferred, chosen) = self.catalog.sound_type_choice(&id)?;
            let sound_type = chosen.unwrap_or(inferred);
            let recorded = recorded.get(id.as_str());
            let on_card =
                recorded.is_some_and(|f| on_disk.contains_key(&f.card_path.to_lowercase()));
            *to_copy.entry(sound_type).or_default() += usize::from(!on_card);
            if leave_out.contains(&sound_type) {
                continue;
            }
            if on_card {
                skipped.push(id);
                continue;
            }
            let row = self.known_sample(&id)?;
            let card_path = match recorded {
                Some(missing) => missing.card_path.clone(),
                None => names.claim(sound_type, &row.pack, &row.name),
            };
            sources.push(self.original_path(&row.path)?);
            files.push(PlannedFile {
                size: self.catalog.version_size(&row.path)?,
                sample_id: id,
                version_path: row.path,
                card_path,
            });
        }

        let bytes_needed = if files.is_empty() {
            0
        } else {
            let clusters: u64 = files.iter().map(|f| f.size.div_ceil(cluster)).sum();
            (clusters + new_folders(&card.root, &files) as u64) * cluster
                + CardRecord::space_to_add(&card.root, files.len(), cluster)
        };
        let sound_types = to_copy
            .into_iter()
            .map(|(sound_type, to_copy)| SoundTypeCount {
                sound_type,
                to_copy,
            })
            .collect();
        Ok(UploadJob {
            plan: UploadPlan {
                files,
                skipped,
                not_in_library,
                bytes_needed,
                free_bytes: card.free_bytes,
                sound_types,
            },
            card_root: card.root,
            sources,
        })
    }
}

impl UploadJob {
    /// What this Upload will do.
    pub fn plan(&self) -> &UploadPlan {
        &self.plan
    }

    /// Copy each planned file byte-for-byte, recording it on the Card as it
    /// goes, and reporting progress after each. A file that cannot be copied is
    /// reported as failed and the rest carry on. An existing file is never
    /// overwritten.
    pub fn run(self, progress: impl FnMut(UploadProgress)) -> Result<UploadSummary> {
        self.run_until(progress, || false)
    }

    /// [`UploadJob::run`], stopping before the next file once `cancelled` says so.
    pub fn run_until(
        self,
        mut progress: impl FnMut(UploadProgress),
        cancelled: impl Fn() -> bool,
    ) -> Result<UploadSummary> {
        let mut summary = UploadSummary {
            added: Vec::new(),
            skipped: self.plan.skipped,
            failed: self
                .plan
                .not_in_library
                .into_iter()
                .map(|sample_id| FailedUpload {
                    sample_id,
                    reason: "not found in the Library at the last Rescan".to_string(),
                })
                .collect(),
            cancelled: false,
        };
        if self.plan.files.is_empty() {
            return Ok(summary);
        }
        let mut done = UploadProgress {
            files_done: 0,
            files_total: self.plan.files.len(),
            bytes_done: 0,
            bytes_total: self.plan.files.iter().map(|f| f.size).sum(),
        };
        let mut writer = RecordWriter::start(&self.card_root)?;
        for (file, source) in self.plan.files.into_iter().zip(&self.sources) {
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
                uploaded_at: std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_secs()),
            };
            match writer.add(source, recorded) {
                Ok(()) => summary.added.push(UploadedFile {
                    sample_id: file.sample_id,
                    card_path: file.card_path,
                }),
                Err(e) => summary.failed.push(FailedUpload {
                    sample_id: file.sample_id,
                    reason: e.to_string(),
                }),
            }
            done.files_done += 1;
            done.bytes_done += size;
            progress(done.clone());
        }
        writer.finish();
        Ok(summary)
    }
}

/// The file names in use in each folder of the Managed Folder: on the Card,
/// recorded, or claimed by this Upload.
struct CardNames {
    /// By the folder's Card path, lower-cased.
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

    /// A free Card path in the folder for `sound_type`, claimed for a Sample.
    fn claim(&mut self, sound_type: SoundType, pack: &str, sample_name: &str) -> String {
        let folder = format!("/{MANAGED_FOLDER}/{}", sound_type.as_str());
        let names = self.folders.entry(folder.to_lowercase()).or_default();
        let name = names.claim(pack, sample_name);
        format!("{folder}/{name}")
    }
}

/// How many folders the planned files need that are not on the Card yet.
fn new_folders(card_root: &Path, files: &[PlannedFile]) -> usize {
    let holding: HashSet<&str> = files
        .iter()
        .filter_map(|f| f.card_path.rsplit_once('/'))
        .map(|(folder, _)| folder)
        .collect();
    let mut new: HashSet<PathBuf> = HashSet::new();
    for card_folder in holding {
        let mut folder = on_card(card_root, card_folder);
        while folder != card_root && !folder.exists() {
            new.insert(folder.clone());
            folder.pop();
        }
    }
    new.len()
}
