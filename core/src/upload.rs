//! Upload: copying chosen Samples (the checked ones or a whole Crate) into the
//! Managed Folder on the Card, `/LIB/<SOUND TYPE>/`, under short Card names,
//! and recording each file in the record file. Upload only ever adds: it never
//! overwrites, moves or erases a file, and writes nothing outside `/LIB`.
//!
//! A Sample's Card path is decided here, once (ADR 0001): a Sample already on
//! the Card is skipped, and one recorded but missing goes back to its recorded
//! path.

use crate::card_namer::card_name;
use crate::card_record::{on_card, CardRecord, RecordedFile, MANAGED_FOLDER};
use crate::{Core, Error, Result, SoundType};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Which Samples an Upload takes.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum UploadSource {
    /// The checked Samples.
    Checked,
    /// Every Sample in a Crate.
    Crate { crate_id: i64 },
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
    /// plus new folders and the record file.
    pub bytes_needed: u64,
    /// Free space on the Card now.
    pub free_bytes: u64,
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

    /// Plan an Upload and make sure it fits. Refused, before anything is
    /// written, if the Card has too little free space.
    pub fn start_upload(&self, source: &UploadSource) -> Result<UploadJob> {
        let job = self.upload_job(source)?;
        if job.plan.bytes_needed > job.plan.free_bytes {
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
        };
        let record = CardRecord::read(&card.root)?;
        let cluster = card.cluster_size.max(1);
        let whole_clusters = |bytes: u64| bytes.div_ceil(cluster) * cluster;

        let mut files = Vec::new();
        let mut sources = Vec::new();
        let mut skipped = Vec::new();
        let mut names = CardNames::new(&card.root, &record);
        for id in sample_ids {
            let row = self.known_sample(&id)?;
            let card_path = match record.file_of(&id) {
                Some(recorded) if on_card(&card.root, &recorded.card_path).exists() => {
                    skipped.push(id);
                    continue;
                }
                Some(recorded) => recorded.card_path.clone(),
                None => {
                    let (inferred, chosen) = self.catalog.sound_type_choice(&id)?;
                    names.claim(chosen.unwrap_or(inferred), &row.pack, &row.name)
                }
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
            let new_folders = names.new_folders(&files) as u64;
            let record_growth = CardRecord::size_on_card(&card.root) + 512 * files.len() as u64;
            files.iter().map(|f| whole_clusters(f.size)).sum::<u64>()
                + new_folders * cluster
                + whole_clusters(record_growth)
        };
        Ok(UploadJob {
            plan: UploadPlan {
                files,
                skipped,
                not_in_library,
                bytes_needed,
                free_bytes: card.free_bytes,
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

    /// Copy each planned file byte-for-byte, recording it on the Card as soon
    /// as it is complete, and reporting progress after each. A file that cannot
    /// be copied is reported as failed and the rest carry on. An existing file
    /// is never overwritten.
    pub fn run(self, mut progress: impl FnMut(UploadProgress)) -> Result<UploadSummary> {
        let mut record = CardRecord::read(&self.card_root)?;
        let mut summary = UploadSummary {
            added: Vec::new(),
            skipped: self.plan.skipped.clone(),
            failed: self
                .plan
                .not_in_library
                .iter()
                .map(|id| FailedUpload {
                    sample_id: id.clone(),
                    reason: "not found in the Library at the last Rescan".to_string(),
                })
                .collect(),
        };
        let mut done = UploadProgress {
            files_done: 0,
            files_total: self.plan.files.len(),
            bytes_done: 0,
            bytes_total: self.plan.files.iter().map(|f| f.size).sum(),
        };
        for (file, source) in self.plan.files.iter().zip(&self.sources) {
            match self.copy_and_record(file, source, &mut record) {
                Ok(()) => summary.added.push(UploadedFile {
                    sample_id: file.sample_id.clone(),
                    card_path: file.card_path.clone(),
                }),
                Err(e) => summary.failed.push(FailedUpload {
                    sample_id: file.sample_id.clone(),
                    reason: e.to_string(),
                }),
            }
            done.files_done += 1;
            done.bytes_done += file.size;
            progress(done.clone());
        }
        Ok(summary)
    }

    fn copy_and_record(
        &self,
        file: &PlannedFile,
        source: &Path,
        record: &mut CardRecord,
    ) -> Result<()> {
        let target = on_card(&self.card_root, &file.card_path);
        copy_new(source, &target)?;
        let recorded = RecordedFile {
            card_path: file.card_path.clone(),
            sample_id: file.sample_id.clone(),
            version_path: file.version_path.clone(),
            size: std::fs::metadata(&target)?.len(),
            uploaded_at: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs()),
        };
        if let Err(e) = record.add(recorded, &self.card_root) {
            // Unrecorded, the file would be a stranger in the Managed Folder.
            let _ = std::fs::remove_file(&target);
            return Err(e);
        }
        Ok(())
    }
}

/// Copy `source` to a new file `target`, creating its folders. Fails, writing
/// nothing, if `target` exists; a partly written copy is removed.
fn copy_new(source: &Path, target: &Path) -> Result<()> {
    let mut from = std::fs::File::open(source)?;
    std::fs::create_dir_all(target.parent().expect("a Card path has a folder"))?;
    let mut to = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(target)?;
    let copied = std::io::copy(&mut from, &mut to).and_then(|_| to.sync_all());
    if let Err(e) = copied {
        drop(to);
        let _ = std::fs::remove_file(target);
        return Err(e.into());
    }
    Ok(())
}

/// The file names in use in each Sound Type folder of the Managed Folder (on
/// the Card, recorded, or claimed by this Upload), lower-cased since the
/// Card's file system ignores case.
struct CardNames<'a> {
    card_root: &'a Path,
    recorded: Vec<String>,
    taken: std::collections::HashMap<String, HashSet<String>>,
}

impl<'a> CardNames<'a> {
    fn new(card_root: &'a Path, record: &CardRecord) -> Self {
        CardNames {
            card_root,
            recorded: record
                .files
                .iter()
                .map(|f| f.card_path.to_lowercase())
                .collect(),
            taken: Default::default(),
        }
    }

    /// A free Card path in the folder for `sound_type`, claimed for a Sample.
    fn claim(&mut self, sound_type: SoundType, pack: &str, sample_name: &str) -> String {
        let folder = format!("/{MANAGED_FOLDER}/{}", sound_type.as_str());
        let taken = self.taken.entry(folder.clone()).or_insert_with(|| {
            let on_disk = std::fs::read_dir(on_card(self.card_root, &folder))
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.file_name().to_string_lossy().to_lowercase());
            let prefix = format!("{}/", folder.to_lowercase());
            let recorded = self
                .recorded
                .iter()
                .filter_map(|p| p.strip_prefix(&prefix))
                .map(str::to_string);
            on_disk.chain(recorded).collect()
        });
        let name = card_name(pack, sample_name, |n| taken.contains(&n.to_lowercase()));
        taken.insert(name.to_lowercase());
        format!("{folder}/{name}")
    }

    /// How many folders the planned files need that are not on the Card yet.
    fn new_folders(&self, files: &[PlannedFile]) -> usize {
        let mut folders: HashSet<PathBuf> = HashSet::new();
        for file in files {
            let mut folder = on_card(self.card_root, &file.card_path);
            while folder.pop() && folder != self.card_root {
                if !folder.exists() {
                    folders.insert(folder.clone());
                }
            }
        }
        folders.len()
    }
}
