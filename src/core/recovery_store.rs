//! Durable private storage for restart-spanning recovery records.
//!
//! Adapters own the recovery root directory. This module never writes a user
//! document path. Records are staged with private exclusive creation, synced,
//! then installed or replaced atomically. Corrupt records are moved into a
//! quarantine directory instead of being deleted silently. Quarantine failures
//! are reported on the scan entry rather than swallowed.

#[cfg(any(not(unix), test))]
use std::fs;
use std::fs::{File, TryLockError};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[cfg(test)]
use noter_platform::{CommitReceipt, InstallNewOutcome, ReplaceExistingOutcome};
#[cfg(unix)]
use noter_platform::{UnixRecoveryDirectory, UnixRecoveryNamespace};
#[cfg(windows)]
use noter_platform::{
    WindowsRecoveryDirectory, WindowsRecoveryEntryName, WindowsRecoveryNamespace,
};

use super::recovery::{
    RECOVERY_MAGIC, RECOVERY_SCHEMA_VERSION, RecoveryInstanceId, RecoveryQuarantineReason,
    RecoverySnapshot, RecoveryStartupDisposition, ValidatedRecoveryMetadata,
    ValidatedRecoveryRecord, validate_recovery_metadata, validate_recovery_record,
};
#[cfg(windows)]
use super::save::ContentFingerprint;

/// Subdirectory of the recovery root that holds active records.
pub const RECOVERY_RECORDS_DIR: &str = "records";

/// Subdirectory that holds quarantined corrupt or unsupported records.
pub const RECOVERY_QUARANTINE_DIR: &str = "quarantine";

/// Private recovery root beneath the platform-selected application state root.
pub const RECOVERY_STATE_SUBDIR: &str = "recovery";

/// Maximum number of restore offers presented from one startup scan.
///
/// A bounded scan reports omissions explicitly so callers never interpret the
/// returned set as globally complete.
pub const MAX_STARTUP_RECOVERY_OFFERS: usize = 32;

/// Maximum eligible recovery candidates inspected by one startup scan.
pub const MAX_STARTUP_RECOVERY_FILES: usize = 256;

/// Maximum raw directory entries enumerated by one startup scan.
///
/// Non-files, live markers, and records proven to belong to a living instance
/// do not consume the smaller eligible-candidate budget above. Stale live
/// markers are removed under an exclusive claim so bounded later scans make
/// progress through crash residue instead of revisiting it forever.
pub const MAX_STARTUP_RECOVERY_DIRECTORY_ENTRIES: usize = 1024;

/// Maximum aggregate encoded bytes read by one startup scan.
pub const MAX_STARTUP_RECOVERY_BYTES: u64 = 128 * 1024 * 1024;

/// Maximum quarantine results retained for the startup UI.
pub const MAX_STARTUP_QUARANTINE_RESULTS: usize = 32;

/// Maximum exact superseded artifacts retained behind one primary offer.
pub const MAX_SUPERSEDED_RECOVERY_HANDLES: usize = 16;

/// Maximum directory entries inspected by one owned-artifact cleanup.
const MAX_OWNED_RECOVERY_CLEANUP_FILES: usize = 256;

/// Maximum individual recovery file size accepted during a startup scan.
pub const MAX_RECOVERY_FILE_BYTES: u64 = 64 * 1024 * 1024 + 256 * 1024;

/// Opaque exact reference to one validated on-disk recovery artifact.
#[derive(Debug)]
pub struct RecoveryRecordHandle {
    path: PathBuf,
    metadata: ValidatedRecoveryMetadata,
    file: File,
    facts: noter_platform::FileFacts,
    encoded_len: u64,
}

impl RecoveryRecordHandle {
    /// Returns the validated metadata bound to this exact artifact.
    pub const fn metadata(&self) -> &ValidatedRecoveryMetadata {
        &self.metadata
    }

    fn try_clone_for_cleanup(&self) -> io::Result<Self> {
        Ok(Self {
            path: self.path.clone(),
            metadata: self.metadata.clone(),
            file: self.file.try_clone()?,
            facts: self.facts,
            encoded_len: self.encoded_len,
        })
    }
}

/// One bounded restore offer and exact causally superseded artifacts.
#[derive(Debug)]
pub struct RecoveryOffer {
    primary: Box<RecoveryRecordHandle>,
    superseded: Vec<RecoveryRecordHandle>,
    superseded_omitted: bool,
}

impl RecoveryOffer {
    /// Clones the exact open handles so a failed deletion can retain the
    /// original offer for an in-session retry.
    ///
    /// # Errors
    ///
    /// Returns an I/O error if any handle cannot be cloned.
    pub fn try_clone_for_cleanup(&self) -> io::Result<Self> {
        Ok(Self {
            primary: Box::new(self.primary.try_clone_for_cleanup()?),
            superseded: self
                .superseded
                .iter()
                .map(RecoveryRecordHandle::try_clone_for_cleanup)
                .collect::<io::Result<Vec<_>>>()?,
            superseded_omitted: self.superseded_omitted,
        })
    }

    /// Returns the primary exact artifact selected for restore.
    pub const fn primary(&self) -> &RecoveryRecordHandle {
        &self.primary
    }

    /// Returns validated metadata for the primary artifact.
    pub const fn metadata(&self) -> &ValidatedRecoveryMetadata {
        self.primary.metadata()
    }

    /// Returns exact older artifacts in deletion-safe order.
    ///
    /// Callers should delete these before deleting [`Self::primary`].
    pub fn superseded(&self) -> &[RecoveryRecordHandle] {
        &self.superseded
    }

    /// Returns whether additional superseded artifacts were intentionally left.
    pub const fn superseded_omitted(&self) -> bool {
        self.superseded_omitted
    }

    /// Consumes the offer into exact cleanup handles, primary last.
    pub fn into_cleanup_handles(mut self) -> Vec<RecoveryRecordHandle> {
        self.superseded.push(*self.primary);
        self.superseded
    }
}

/// Startup classification that never retains recovery document content.
#[derive(Debug)]
pub enum RecoveryScanDisposition {
    /// Offer one bounded metadata-only recovery lineage branch.
    Offer(RecoveryOffer),
    /// A corrupt or unsupported artifact was quarantined or reported.
    Quarantine(RecoveryQuarantineReason),
}

/// One bounded startup scan result paired with its best-known on-disk path.
#[derive(Debug)]
pub struct RecoveryScanEntry {
    path: PathBuf,
    disposition: RecoveryScanDisposition,
    /// Present when quarantine was required but the move failed.
    quarantine_error: Option<String>,
}

impl RecoveryScanEntry {
    /// Returns the best-known path of the artifact after the scan.
    ///
    /// For successfully quarantined records this is the quarantine path. When
    /// quarantine fails it remains the original records path.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Returns the metadata-only startup disposition for this path.
    pub const fn disposition(&self) -> &RecoveryScanDisposition {
        &self.disposition
    }

    /// Returns a short quarantine failure message when relocation failed.
    pub fn quarantine_error(&self) -> Option<&str> {
        self.quarantine_error.as_deref()
    }

    /// Returns whether the artifact still lives under the active records dir.
    pub fn remains_in_records(&self) -> bool {
        self.path
            .parent()
            .and_then(|parent| parent.file_name())
            .is_some_and(|name| name == RECOVERY_RECORDS_DIR)
    }

    /// Consumes the entry into path and disposition.
    pub fn into_parts(self) -> (PathBuf, RecoveryScanDisposition) {
        (self.path, self.disposition)
    }
}

/// Bounded result of one recovery startup scan.
#[derive(Debug, Default)]
pub struct RecoveryStartupScan {
    entries: Vec<RecoveryScanEntry>,
    omission_flags: u8,
    quarantine_results_omitted: usize,
}

const FILE_LIMIT_REACHED: u8 = 0b0_0001;
const BYTE_LIMIT_REACHED: u8 = 0b0_0010;
const OFFERS_OMITTED: u8 = 0b0_0100;
const SUPERSEDED_HANDLES_OMITTED: u8 = 0b0_1000;
const DIRECTORY_LIMIT_REACHED: u8 = 0b1_0000;

impl RecoveryStartupScan {
    const fn note_omission(&mut self, flag: u8) {
        self.omission_flags |= flag;
    }

    /// Returns bounded metadata offers and quarantine results.
    pub fn entries(&self) -> &[RecoveryScanEntry] {
        &self.entries
    }

    /// Consumes the scan into its bounded entries.
    pub fn into_entries(self) -> Vec<RecoveryScanEntry> {
        self.entries
    }

    /// Returns whether eligible recovery candidates exceeded their scan bound.
    pub const fn limit_reached(&self) -> bool {
        self.omission_flags & FILE_LIMIT_REACHED != 0
    }

    /// Returns whether raw directory entries exceeded their hard scan bound.
    pub const fn directory_limit_reached(&self) -> bool {
        self.omission_flags & DIRECTORY_LIMIT_REACHED != 0
    }

    /// Returns whether the aggregate encoded-byte scan budget was exhausted.
    pub const fn byte_limit_reached(&self) -> bool {
        self.omission_flags & BYTE_LIMIT_REACHED != 0
    }

    /// Returns whether valid incomparable offers exceeded the offer bound.
    pub const fn offers_omitted(&self) -> bool {
        self.omission_flags & OFFERS_OMITTED != 0
    }

    /// Returns whether exact superseded cleanup handles exceeded their bound.
    pub const fn superseded_handles_omitted(&self) -> bool {
        self.omission_flags & SUPERSEDED_HANDLES_OMITTED != 0
    }

    /// Returns the number of processed quarantine results omitted from the UI.
    pub const fn quarantine_results_omitted(&self) -> usize {
        self.quarantine_results_omitted
    }

    /// Returns whether any bounded scan result was intentionally omitted.
    pub const fn has_omissions(&self) -> bool {
        self.omission_flags != 0 || self.quarantine_results_omitted != 0
    }
}

/// Exclusive instance lease proving that one offered recovery instance is dead.
#[derive(Debug)]
pub struct RecoveryInstanceClaim {
    lease: RecoveryLiveLease,
}

#[derive(Debug)]
struct LockedLiveFile {
    file: File,
    facts: noter_platform::FileFacts,
}

/// Process-lifetime lease for one recovery instance.
///
/// Two independently locked paths keep one pathname rebind from hiding a live
/// owner. Both objects remain locked until facts-bound release completes.
#[derive(Debug)]
pub struct RecoveryLiveLease {
    instance_id: RecoveryInstanceId,
    primary: LockedLiveFile,
    guard: LockedLiveFile,
}

impl RecoveryLiveLease {
    /// Returns the logical recovery instance protected by this lease.
    pub const fn instance_id(&self) -> RecoveryInstanceId {
        self.instance_id
    }
}

impl std::ops::Deref for RecoveryStartupScan {
    type Target = [RecoveryScanEntry];

    fn deref(&self) -> &Self::Target {
        self.entries()
    }
}

impl IntoIterator for RecoveryStartupScan {
    type Item = RecoveryScanEntry;
    type IntoIter = std::vec::IntoIter<RecoveryScanEntry>;

    fn into_iter(self) -> Self::IntoIter {
        self.entries.into_iter()
    }
}

/// Private recovery directory layout beneath a platform state root.
#[derive(Clone)]
pub struct RecoveryStore {
    root: PathBuf,
    #[cfg(unix)]
    namespace: Arc<UnixRecoveryNamespace>,
    #[cfg(windows)]
    namespace: Arc<WindowsRecoveryNamespace>,
}

/// Recovery entries are reached through the held directories of the bound
/// namespace on Unix. Windows entry creation, opens, and classification are
/// handle-relative; its remaining operations use paths inside held,
/// delete-protected directories.
impl RecoveryStore {
    #[cfg(windows)]
    fn windows_bound_directory(&self, directory: &Path) -> io::Result<&WindowsRecoveryDirectory> {
        [self.namespace.records(), self.namespace.quarantine()]
            .into_iter()
            .find(|bound| bound.path() == directory)
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "the path is outside the bound recovery directories",
                )
            })
    }

    #[cfg(windows)]
    fn windows_bound_entry<'a>(
        &'a self,
        path: &'a Path,
    ) -> io::Result<(&'a WindowsRecoveryDirectory, &'a std::ffi::OsStr)> {
        let name = path.file_name().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "a recovery entry needs a name")
        })?;
        let parent = path.parent().unwrap_or_else(|| Path::new(""));
        [self.namespace.records(), self.namespace.quarantine()]
            .into_iter()
            .find(|bound| bound.path() == parent)
            .map(|bound| (bound, name))
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "the path is outside the bound recovery directories",
                )
            })
    }

    #[cfg(unix)]
    fn unix_bound_directory(&self, directory: &Path) -> io::Result<&UnixRecoveryDirectory> {
        [self.namespace.records(), self.namespace.quarantine()]
            .into_iter()
            .find(|bound| bound.path() == directory)
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "the path is outside the bound recovery directories",
                )
            })
    }

    #[cfg(unix)]
    fn unix_bound_entry<'a>(
        &'a self,
        path: &'a Path,
    ) -> io::Result<(&'a UnixRecoveryDirectory, &'a std::ffi::OsStr)> {
        let name = path.file_name().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "a recovery entry needs a name")
        })?;
        let directory =
            self.unix_bound_directory(path.parent().unwrap_or_else(|| Path::new("")))?;
        Ok((directory, name))
    }

    /// Refuses a pathname outside the held records and quarantine directories.
    #[cfg(not(any(unix, windows)))]
    fn windows_require_bound_directory(&self, directory: &Path) -> io::Result<()> {
        if directory == self.records_dir() || directory == self.quarantine_dir() {
            Ok(())
        } else {
            Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "the path is outside the bound recovery directories",
            ))
        }
    }

    #[cfg(not(any(unix, windows)))]
    fn windows_require_bound_entry(&self, path: &Path) -> io::Result<()> {
        self.windows_require_bound_directory(path.parent().unwrap_or_else(|| Path::new("")))
    }

    fn entry_open_existing(&self, path: &Path) -> io::Result<File> {
        #[cfg(unix)]
        {
            let (directory, name) = self.unix_bound_entry(path)?;
            directory.open_existing(name)
        }
        #[cfg(windows)]
        {
            let (directory, name) = self.windows_bound_entry(path)?;
            directory.open_existing(name)
        }
        #[cfg(not(any(unix, windows)))]
        {
            self.windows_require_bound_entry(path)?;
            noter_platform::open_existing_no_follow(path)
        }
    }

    fn entry_open_for_cleanup(&self, path: &Path) -> io::Result<File> {
        #[cfg(unix)]
        {
            self.entry_open_existing(path)
        }
        #[cfg(windows)]
        {
            let (directory, name) = self.windows_bound_entry(path)?;
            directory.open_for_cleanup(name)
        }
        #[cfg(not(any(unix, windows)))]
        {
            self.windows_require_bound_entry(path)?;
            noter_platform::open_for_cleanup(path)
        }
    }

    fn entry_create_private_new(&self, path: &Path) -> io::Result<File> {
        #[cfg(unix)]
        {
            let (directory, name) = self.unix_bound_entry(path)?;
            directory.create_private_new(name)
        }
        #[cfg(windows)]
        {
            let (directory, name) = self.windows_bound_entry(path)?;
            directory.create_private_new(name)
        }
        #[cfg(not(any(unix, windows)))]
        {
            self.windows_require_bound_entry(path)?;
            noter_platform::create_private_new_file(path)
        }
    }

    fn entry_remove(&self, path: &Path) -> io::Result<()> {
        #[cfg(unix)]
        {
            let (directory, name) = self.unix_bound_entry(path)?;
            directory.remove(name)
        }
        #[cfg(not(unix))]
        {
            let opened = self.entry_open_for_cleanup(path)?;
            noter_platform::delete_open_file(&opened)
        }
    }

    /// Removes `path` only while it still names `expected`. On Unix the check
    /// and removal are relative to the held private directory.
    fn entry_remove_if_identifies(&self, path: &Path, expected: &File) -> io::Result<()> {
        #[cfg(unix)]
        {
            let (directory, name) = self.unix_bound_entry(path)?;
            directory.remove_if_identifies(name, expected)
        }
        #[cfg(not(unix))]
        {
            self.windows_remove_if_named_identity(
                path,
                noter_platform::file_facts(expected)?.identity(),
            )
        }
    }

    #[cfg(not(unix))]
    fn windows_remove_if_named_identity(
        &self,
        path: &Path,
        expected: noter_platform::FileIdentity,
    ) -> io::Result<()> {
        let opened = self.entry_open_for_cleanup(path)?;
        windows_remove_if_named_with(&opened, expected, || Ok(()))
    }

    fn entry_is_file(&self, path: &Path) -> io::Result<bool> {
        #[cfg(unix)]
        {
            let (directory, name) = self.unix_bound_entry(path)?;
            directory.is_regular_file(name)
        }
        #[cfg(windows)]
        {
            let (directory, name) = self.windows_bound_entry(path)?;
            directory.is_regular_file(name)
        }
        #[cfg(not(any(unix, windows)))]
        {
            self.windows_require_bound_entry(path)?;
            fs::symlink_metadata(path).map(|metadata| metadata.file_type().is_file())
        }
    }

    /// Lists at most `limit` entries of a recovery directory as paths.
    fn entry_paths(&self, directory: &Path, limit: usize) -> io::Result<Vec<io::Result<PathBuf>>> {
        #[cfg(unix)]
        {
            Ok(self
                .unix_bound_directory(directory)?
                .entry_names(limit)?
                .into_iter()
                .map(|name| Ok(directory.join(name)))
                .collect())
        }
        #[cfg(windows)]
        {
            Ok(self
                .windows_bound_directory(directory)?
                .entry_names(limit)?
                .into_iter()
                .map(|name| Ok(directory.join(name)))
                .collect())
        }
        #[cfg(not(any(unix, windows)))]
        {
            self.windows_require_bound_directory(directory)?;
            Ok(fs::read_dir(directory)?
                .take(limit)
                .map(|entry| entry.map(|entry| entry.path()))
                .collect())
        }
    }

    fn sync_entry_directory(&self, path: &Path) -> io::Result<noter_platform::ParentSyncOutcome> {
        #[cfg(unix)]
        {
            self.unix_bound_entry(path)?.0.sync()?;
            Ok(noter_platform::ParentSyncOutcome::Synced)
        }
        #[cfg(windows)]
        {
            self.windows_bound_entry(path)?.0.sync()
        }
        #[cfg(not(any(unix, windows)))]
        {
            self.windows_require_bound_entry(path)?;
            noter_platform::sync_parent(path)
        }
    }
}

#[cfg(not(unix))]
fn windows_remove_if_named_with(
    named: &File,
    expected: noter_platform::FileIdentity,
    after_open: impl FnOnce() -> io::Result<()>,
) -> io::Result<()> {
    if noter_platform::file_facts(named)?.identity() != expected {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "the recovery entry no longer identifies the opened file",
        ));
    }
    after_open()?;
    noter_platform::delete_open_file(named)
}

fn recovery_directory_error_is_missing(kind: io::ErrorKind) -> bool {
    kind == io::ErrorKind::NotFound
}

impl RecoveryStore {
    #[cfg(test)]
    fn open(root: impl Into<PathBuf>) -> io::Result<Self> {
        Self::open_in_state(root.into().join("state"))
    }

    /// Opens the production recovery layout beneath a platform state root.
    ///
    /// The state, recovery, records, and quarantine directories are validated
    /// and retained before recovery content can be written. On Unix every
    /// record, lease, and quarantine operation then goes through the held
    /// directories. Windows creation and opens are handle-relative while its
    /// remaining pathname operations stay inside held, delete-protected
    /// directories.
    ///
    /// # Errors
    ///
    /// Returns an I/O error when the state path is unsafe or unsupported, or
    /// when the recovery layout cannot be created.
    pub fn open_in_state(state_root: impl Into<PathBuf>) -> io::Result<Self> {
        let state_root = state_root.into();
        #[cfg(windows)]
        {
            let namespace = WindowsRecoveryNamespace::open_or_create(
                &state_root,
                std::ffi::OsStr::new(RECOVERY_STATE_SUBDIR),
            )?;
            Ok(Self {
                root: namespace.recovery().path().to_path_buf(),
                namespace: Arc::new(namespace),
            })
        }
        #[cfg(unix)]
        {
            let namespace = UnixRecoveryNamespace::open_or_create(
                &state_root,
                std::ffi::OsStr::new(RECOVERY_STATE_SUBDIR),
            )?;
            Ok(Self {
                root: namespace.recovery().path().to_path_buf(),
                namespace: Arc::new(namespace),
            })
        }
        #[cfg(not(any(unix, windows)))]
        {
            let _ = state_root;
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "crash recovery is unsupported on this operating system",
            ))
        }
    }

    /// Returns the recovery root directory.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Returns the active records directory.
    pub fn records_dir(&self) -> PathBuf {
        self.root.join(RECOVERY_RECORDS_DIR)
    }

    /// Returns the quarantine directory.
    pub fn quarantine_dir(&self) -> PathBuf {
        self.root.join(RECOVERY_QUARANTINE_DIR)
    }

    /// Returns the stable active path for one editor instance.
    pub fn record_path(&self, instance_id: RecoveryInstanceId) -> PathBuf {
        self.records_dir()
            .join(format!("{}.rec", hex16(&instance_id.as_bytes())))
    }

    /// Returns the live-lease sibling that marks an instance as still running.
    pub fn live_path(&self, instance_id: RecoveryInstanceId) -> PathBuf {
        self.records_dir()
            .join(format!("{}.live", hex16(&instance_id.as_bytes())))
    }

    /// Returns the independent live-lease guard for one editor instance.
    pub fn live_guard_path(&self, instance_id: RecoveryInstanceId) -> PathBuf {
        self.records_dir()
            .join(format!("{}.guard", hex16(&instance_id.as_bytes())))
    }

    /// Holds an exclusive lock that another Noter window can probe without
    /// deleting this instance's recovery record.
    ///
    /// The returned file must stay open for the session. Dropping it releases
    /// the lock so a later launch can offer restore after a crash.
    ///
    /// # Errors
    ///
    /// Returns an I/O error when the live file cannot be created or locked.
    pub fn try_hold_live_lease(
        &self,
        instance_id: RecoveryInstanceId,
    ) -> io::Result<RecoveryLiveLease> {
        let attempt = (|| {
            let primary_path = self.live_path(instance_id);
            let primary = acquire_live_file(self, &primary_path)?;
            let guard_path = self.live_guard_path(instance_id);
            let guard = match acquire_live_file(self, &guard_path) {
                Ok(guard) => guard,
                Err(error) => {
                    let _ = delete_locked_live_path(self, &primary_path, &primary);
                    return Err(error);
                }
            };
            Ok(RecoveryLiveLease {
                instance_id,
                primary,
                guard,
            })
        })();
        match attempt {
            Ok(lease) => Ok(lease),
            Err(error) => Err(classify_live_lease_acquisition_error(error, || {
                self.instance_is_live(instance_id).unwrap_or(false)
            })),
        }
    }

    /// Returns whether another living Noter window still holds this instance.
    ///
    /// # Errors
    ///
    /// Returns an I/O error when ownership cannot be determined. Callers must
    /// fail closed rather than expose a potentially live record for restore or
    /// discard.
    pub fn instance_is_live(&self, instance_id: RecoveryInstanceId) -> io::Result<bool> {
        let primary = probe_live_path(self, &self.live_path(instance_id))?;
        let guard = probe_live_path(self, &self.live_guard_path(instance_id))?;
        Ok(primary == Some(true) || guard == Some(true))
    }

    /// Persists one recovery snapshot under its instance identity.
    ///
    /// # Errors
    ///
    /// Returns an I/O error when private staging, write, sync, install, or
    /// replace fails.
    pub fn persist(&self, snapshot: &RecoverySnapshot) -> io::Result<()> {
        let destination = self.record_path(snapshot.instance_id());
        let encoded = snapshot.encode();
        #[cfg(unix)]
        {
            write_atomic_private_unix(self, &destination, snapshot.instance_id(), &encoded)
        }
        #[cfg(windows)]
        {
            write_atomic_private_windows(self, &destination, snapshot.instance_id(), &encoded)
        }
        #[cfg(not(any(unix, windows)))]
        {
            let _ = (destination, encoded);
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "recovery persistence is unsupported on this operating system",
            ))
        }
    }

    /// Removes only the active record for an owned instance after save or
    /// worker invalidation. The process-lifetime live lease remains intact.
    ///
    /// Missing files are treated as success so cleanup is idempotent.
    ///
    /// # Errors
    ///
    /// Returns an I/O error when an existing record cannot be removed.
    pub fn delete_record(&self, instance_id: RecoveryInstanceId) -> io::Result<()> {
        remove_file_if_present(self, &self.record_path(instance_id))
    }

    /// Removes the canonical record and only keyed temporary artifacts owned by
    /// one instance, without opening or parsing unrelated recovery content.
    ///
    /// The process-lifetime live lease remains intact.
    ///
    /// # Errors
    ///
    /// Returns the first directory-listing or removal error.
    pub fn delete_owned_artifacts(&self, instance_id: RecoveryInstanceId) -> io::Result<()> {
        let mut first_error = self.delete_record(instance_id).err();
        let records = self.records_dir();
        let dir = match self.entry_paths(&records, MAX_OWNED_RECOVERY_CLEANUP_FILES + 1) {
            Ok(dir) => dir,
            Err(error) => {
                if recovery_directory_error_is_missing(error.kind()) {
                    return first_error.map_or(Ok(()), Err);
                }
                return Err(first_error.unwrap_or(error));
            }
        };
        for (index, next) in dir.into_iter().enumerate() {
            if index == MAX_OWNED_RECOVERY_CLEANUP_FILES {
                if first_error.is_none() {
                    first_error = Some(io::Error::other(
                        "owned recovery cleanup reached its directory-entry bound",
                    ));
                }
                break;
            }
            let candidate = match next {
                Ok(candidate) => candidate,
                Err(error) => {
                    if first_error.is_none() {
                        first_error = Some(error);
                    }
                    continue;
                }
            };
            if keyed_temporary_instance(&candidate) == Some(instance_id)
                && let Err(error) = remove_file_if_present(self, &candidate)
                && first_error.is_none()
            {
                first_error = Some(error);
            }
        }
        first_error.map_or(Ok(()), Err)
    }

    /// Reloads one exact startup handle and returns fully validated content.
    ///
    /// # Errors
    ///
    /// Returns an I/O error when the path cannot be read, no longer validates,
    /// or no longer matches every item of metadata bound into the handle.
    pub fn load_record(
        &self,
        handle: &RecoveryRecordHandle,
    ) -> io::Result<ValidatedRecoveryRecord> {
        let claim = self.claim_offered_record(handle)?;
        let result = self.load_claimed_record(handle, &claim);
        let release = self.release_claim(claim);
        match (result, release) {
            (Ok(record), Ok(())) => Ok(record),
            (Err(error), _) | (Ok(_), Err(error)) => Err(error),
        }
    }

    /// Claims one offered instance and holds its lease until explicitly released.
    ///
    /// # Errors
    ///
    /// Returns [`io::ErrorKind::ResourceBusy`] when another window owns the
    /// instance, or another I/O error when the lease cannot be acquired.
    pub fn claim_offered_record(
        &self,
        handle: &RecoveryRecordHandle,
    ) -> io::Result<RecoveryInstanceClaim> {
        self.claim_instance(handle.metadata.instance_id())
    }

    fn claim_instance(&self, instance_id: RecoveryInstanceId) -> io::Result<RecoveryInstanceClaim> {
        self.try_hold_live_lease(instance_id)
            .map(|lease| RecoveryInstanceClaim { lease })
    }

    /// Reloads an exact handle while its instance claim remains held.
    ///
    /// # Errors
    ///
    /// Returns an I/O error for a mismatched claim, changed open object,
    /// pathname replacement, length change, or failed record validation.
    pub fn load_claimed_record(
        &self,
        handle: &RecoveryRecordHandle,
        claim: &RecoveryInstanceClaim,
    ) -> io::Result<ValidatedRecoveryRecord> {
        require_matching_claim(handle, claim)?;
        load_bound_record(self, handle)
    }

    /// Releases an offered-instance claim and removes its stale lease path.
    ///
    /// # Errors
    ///
    /// Returns an I/O error when the stale lease path cannot be removed.
    pub fn release_claim(&self, claim: RecoveryInstanceClaim) -> io::Result<()> {
        self.release_live_lease(claim.lease)
    }

    /// Releases a process-lifetime lease by deleting both exact locked objects
    /// by handle where supported, or accepting an already-absent exact path,
    /// before either lock is dropped.
    ///
    /// # Errors
    ///
    /// Returns an I/O error when a present path no longer identifies its locked
    /// lease object or facts-bound deletion fails.
    pub fn release_live_lease(&self, lease: RecoveryLiveLease) -> io::Result<()> {
        let primary =
            delete_locked_live_path(self, &self.live_path(lease.instance_id), &lease.primary);
        let guard =
            delete_locked_live_path(self, &self.live_guard_path(lease.instance_id), &lease.guard);
        drop(lease);
        primary.and(guard)
    }

    /// Revalidates and removes one exact startup artifact only while its
    /// instance can be exclusively claimed as dead.
    ///
    /// # Errors
    ///
    /// Returns [`io::ErrorKind::ResourceBusy`] for a live foreign instance and
    /// fails closed when the exact artifact changed or cannot be removed.
    pub fn delete_offered_record(&self, handle: RecoveryRecordHandle) -> io::Result<()> {
        let claim = self.claim_offered_record(&handle)?;
        let result = self.delete_claimed_record(handle, &claim);
        let release = self.release_claim(claim);
        result.and(release)
    }

    /// Deletes one exact open artifact while a matching dead-instance claim is
    /// held. The handle is consumed so Windows deletion can complete.
    ///
    /// # Errors
    ///
    /// Returns an I/O error for a mismatched claim, any identity or content
    /// change, or a failed exact-object deletion.
    pub fn delete_claimed_record(
        &self,
        handle: RecoveryRecordHandle,
        claim: &RecoveryInstanceClaim,
    ) -> io::Result<()> {
        require_matching_claim(&handle, claim)?;
        let _ = load_bound_record(self, &handle)?;
        delete_bound_record(self, handle)
    }

    /// Scans a bounded number of active recovery artifacts into metadata-only
    /// restore offers and quarantine results.
    ///
    /// # Errors
    ///
    /// Returns an I/O error when the records directory or an enumerated entry
    /// cannot be inspected, except for an entry that disappeared concurrently.
    #[allow(clippy::too_many_lines)]
    pub fn scan_startup(&self) -> io::Result<RecoveryStartupScan> {
        let mut scan = RecoveryStartupScan::default();
        let mut paths = Vec::with_capacity(MAX_STARTUP_RECOVERY_FILES);
        let records = self.records_dir();
        let dir = match self.entry_paths(&records, MAX_STARTUP_RECOVERY_DIRECTORY_ENTRIES + 1) {
            Ok(dir) => dir,
            Err(error) => {
                if recovery_directory_error_is_missing(error.kind()) {
                    return Ok(scan);
                }
                return Err(error);
            }
        };
        for (raw_index, next) in dir.into_iter().enumerate() {
            if raw_index == MAX_STARTUP_RECOVERY_DIRECTORY_ENTRIES {
                scan.note_omission(DIRECTORY_LIMIT_REACHED);
                break;
            }
            let path = next?;
            #[cfg(windows)]
            if path
                .file_name()
                .is_none_or(|name| WindowsRecoveryEntryName::new(name).is_err())
            {
                retain_quarantine_result(
                    &mut scan,
                    retained_quarantine_entry(
                        path,
                        RecoveryQuarantineReason::UnsafeName,
                        "Noter left this entry unchanged because its Windows name cannot be opened unambiguously.",
                    ),
                );
                continue;
            }
            let Some(is_file) = startup_entry_is_file(self, &path)? else {
                continue;
            };
            if !is_file {
                continue;
            }
            if let Some(instance_id) = live_instance_from_path(&path) {
                self.cleanup_stale_live_marker(instance_id);
                continue;
            }
            if let Some(instance_id) = recovery_artifact_instance(&path)
                && self.instance_is_live(instance_id)?
            {
                continue;
            }
            if paths.len() == MAX_STARTUP_RECOVERY_FILES {
                scan.note_omission(FILE_LIMIT_REACHED);
                break;
            }
            paths.push(path);
        }
        paths.sort();

        let mut offers = Vec::with_capacity(MAX_STARTUP_RECOVERY_OFFERS);
        let mut scanned_bytes = 0_u64;
        for path in paths {
            let opened = match open_recovery_candidate(self, &path) {
                Ok(opened) => opened,
                Err(OpenRecoveryCandidateFailure::Missing) => continue,
                Err(OpenRecoveryCandidateFailure::Inaccessible(error)) => return Err(error),
                Err(OpenRecoveryCandidateFailure::Invalid(reason)) => {
                    retain_quarantine_result(
                        &mut scan,
                        retained_quarantine_entry(
                            path,
                            reason,
                            "Noter left this recovery pathname unchanged because it could not bind the exact file for safe review.",
                        ),
                    );
                    continue;
                }
            };
            let path_instance = recovery_artifact_instance(&path);
            let Ok(header_instance) = peek_recovery_instance(&opened.file, opened.encoded_len)
            else {
                retain_quarantine_result(
                    &mut scan,
                    retained_quarantine_entry(
                        path,
                        RecoveryQuarantineReason::Truncated,
                        "Noter retained this recovery file because its exact header could not be read safely.",
                    ),
                );
                continue;
            };
            let mut belongs_to_live_instance = false;
            for instance_id in path_instance.into_iter().chain(header_instance) {
                if self.instance_is_live(instance_id)? {
                    belongs_to_live_instance = true;
                    break;
                }
            }
            if belongs_to_live_instance {
                continue;
            }
            let Ok(instance_hint) = reconcile_recovery_instance_ids(path_instance, header_instance)
            else {
                retain_quarantine_result(
                    &mut scan,
                    retained_quarantine_entry(
                        path,
                        RecoveryQuarantineReason::InstanceMismatch,
                        "Noter retained the file because neither named instance can authorize movement.",
                    ),
                );
                continue;
            };
            let Some(next_bytes) = advance_scan_byte_budget(scanned_bytes, opened.encoded_len)
            else {
                scan.note_omission(BYTE_LIMIT_REACHED);
                continue;
            };
            scanned_bytes = next_bytes;
            let Ok(bytes) = read_bound_open_file(&opened.file, opened.facts, opened.encoded_len)
            else {
                retain_quarantine_result(
                    &mut scan,
                    retained_quarantine_entry(
                        path,
                        RecoveryQuarantineReason::Truncated,
                        "Noter retained this recovery file because the exact open artifact changed while it was being read.",
                    ),
                );
                continue;
            };
            if revalidate_path_identity(self, &path, opened.facts, opened.encoded_len).is_err() {
                retain_quarantine_result(
                    &mut scan,
                    retained_quarantine_entry(
                        path,
                        RecoveryQuarantineReason::Truncated,
                        "Noter retained this recovery pathname because it changed after the exact file was opened.",
                    ),
                );
                continue;
            }
            match validate_recovery_metadata(&bytes) {
                Ok(metadata) => {
                    if self.instance_is_live(metadata.instance_id())? {
                        continue;
                    }
                    consider_offer(
                        &mut offers,
                        RecoveryRecordHandle {
                            path,
                            metadata,
                            file: opened.file,
                            facts: opened.facts,
                            encoded_len: opened.encoded_len,
                        },
                        &mut scan.omission_flags,
                    );
                }
                Err(reason) => {
                    retain_quarantine_result(
                        &mut scan,
                        self.quarantine_opened_scan_entry(
                            path,
                            &opened,
                            &bytes,
                            reason,
                            instance_hint,
                        ),
                    );
                }
            }
        }
        offers.sort_by(|left, right| offer_sort_key(left).cmp(&offer_sort_key(right)));
        if offers.iter().any(RecoveryOffer::superseded_omitted) {
            scan.note_omission(SUPERSEDED_HANDLES_OMITTED);
        }
        scan.entries.extend(offers.into_iter().map(|offer| {
            let path = offer.primary.path.clone();
            RecoveryScanEntry {
                path,
                disposition: RecoveryScanDisposition::Offer(offer),
                quarantine_error: None,
            }
        }));
        Ok(scan)
    }

    /// Moves one exact bound recovery file into the quarantine directory.
    ///
    /// # Errors
    ///
    /// Returns an I/O error when the durable quarantine copy cannot be completed,
    /// or when the source cannot be removed or its parent cannot be synchronized
    /// afterward. A completed copy remains available for recovery review. A
    /// missing source is reported as [`io::ErrorKind::NotFound`] rather than
    /// success.
    pub fn quarantine_file(&self, path: &Path) -> io::Result<PathBuf> {
        self.entry_is_file(path)?;
        let opened = open_recovery_candidate(self, path).map_err(|failure| match failure {
            OpenRecoveryCandidateFailure::Missing => io::Error::new(
                io::ErrorKind::NotFound,
                "recovery source disappeared before it could be bound",
            ),
            OpenRecoveryCandidateFailure::Inaccessible(error) => error,
            OpenRecoveryCandidateFailure::Invalid(reason) => {
                io::Error::new(io::ErrorKind::InvalidData, reason.description())
            }
        })?;
        let path_instance = recovery_artifact_instance(path);
        let header_instance = peek_recovery_instance(&opened.file, opened.encoded_len)?;
        let instance_hint = reconcile_recovery_instance_ids(path_instance, header_instance)
            .map_err(|()| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "recovery pathname and encoded instance identities disagree",
                )
            })?;
        let bytes = read_bound_open_file(&opened.file, opened.facts, opened.encoded_len)?;
        let claim = instance_hint
            .map(|instance_id| self.claim_instance(instance_id))
            .transpose()?;
        let result = quarantine_bound_file(self, path, &opened, &bytes);
        let release = claim.map_or(Ok(()), |claim| self.release_claim(claim));
        finish_public_quarantine(result, release)
    }

    fn cleanup_stale_live_marker(&self, instance_id: RecoveryInstanceId) {
        let Ok(claim) = self.claim_instance(instance_id) else {
            return;
        };
        let _ = self.release_claim(claim);
    }

    fn quarantine_opened_scan_entry(
        &self,
        path: PathBuf,
        opened: &OpenedRecoveryCandidate,
        bytes: &[u8],
        reason: RecoveryQuarantineReason,
        instance_hint: Option<RecoveryInstanceId>,
    ) -> RecoveryScanEntry {
        let claim = match instance_hint.map(|instance_id| self.claim_instance(instance_id)) {
            Some(Ok(claim)) => Some(claim),
            Some(Err(error)) => {
                return retained_quarantine_entry(
                    path,
                    reason,
                    &format!(
                        "Noter retained this damaged recovery file because its instance could not be exclusively claimed ({error})."
                    ),
                );
            }
            None => None,
        };
        let quarantine = quarantine_bound_file(self, &path, opened, bytes);
        let release = claim.map_or(Ok(()), |claim| self.release_claim(claim));
        match (quarantine, release) {
            (Ok((quarantined, None)), Ok(())) => RecoveryScanEntry {
                path: quarantined,
                disposition: RecoveryScanDisposition::Quarantine(reason),
                quarantine_error: None,
            },
            (Ok((quarantined, cleanup_error)), release) => RecoveryScanEntry {
                path: quarantined,
                disposition: RecoveryScanDisposition::Quarantine(reason),
                quarantine_error: Some(format!(
                    "Noter preserved the exact damaged recovery bytes in quarantine, but source or instance-claim cleanup was incomplete ({}).",
                    cleanup_error
                        .map(|error| error.to_string())
                        .or_else(|| release.err().map(|error| error.to_string()))
                        .unwrap_or_else(|| "unknown cleanup failure".to_owned())
                )),
            },
            (Err(error), _) => retained_quarantine_entry(
                path,
                reason,
                &format!(
                    "Noter retained this damaged recovery file because exact quarantine could not be completed ({error})."
                ),
            ),
        }
    }
}

fn finish_public_quarantine(
    quarantine: io::Result<(PathBuf, Option<io::Error>)>,
    release: io::Result<()>,
) -> io::Result<PathBuf> {
    match (quarantine, release) {
        (Ok((destination, None)), Ok(())) => Ok(destination),
        (Ok((_, Some(error))) | Err(error), _) | (Ok(_), Err(error)) => Err(error),
    }
}

fn retained_quarantine_entry(
    path: PathBuf,
    reason: RecoveryQuarantineReason,
    message: &str,
) -> RecoveryScanEntry {
    RecoveryScanEntry {
        path,
        disposition: RecoveryScanDisposition::Quarantine(reason),
        quarantine_error: Some(message.to_owned()),
    }
}

fn quarantine_bound_file(
    store: &RecoveryStore,
    path: &Path,
    opened: &OpenedRecoveryCandidate,
    bytes: &[u8],
) -> io::Result<(PathBuf, Option<io::Error>)> {
    quarantine_bound_file_with(store, path, opened, bytes, |path| {
        store.sync_entry_directory(path)
    })
}

fn quarantine_bound_file_with(
    store: &RecoveryStore,
    path: &Path,
    opened: &OpenedRecoveryCandidate,
    bytes: &[u8],
    mut sync_parent: impl FnMut(&Path) -> io::Result<noter_platform::ParentSyncOutcome>,
) -> io::Result<(PathBuf, Option<io::Error>)> {
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) != opened.encoded_len {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "bound recovery bytes do not match the opened artifact length",
        ));
    }
    revalidate_path_identity(store, path, opened.facts, opened.encoded_len)?;
    let (destination, mut quarantine_file) = create_quarantine_copy(store, path, opened, bytes)?;
    if let Err(error) = verify_exact_bytes(&mut quarantine_file, bytes) {
        discard_created_entry(store, &destination, quarantine_file);
        return Err(error);
    }

    noter_platform::sync_file(&quarantine_file)?;
    let _ = sync_parent(&destination)?;
    let cleanup_error = match delete_bound_candidate(store, path, opened) {
        Ok(()) => sync_parent(path).map(|_| ()).err(),
        Err(error) => Some(error),
    };
    drop(quarantine_file);
    Ok((destination, cleanup_error))
}

fn create_quarantine_copy(
    store: &RecoveryStore,
    path: &Path,
    opened: &OpenedRecoveryCandidate,
    bytes: &[u8],
) -> io::Result<(PathBuf, File)> {
    let name = quarantine_copy_name(path, opened.facts.identity(), bytes)?;
    let destination = store.quarantine_dir().join(name);
    let mut file = store
        .entry_create_private_new(&destination)
        .map_err(|error| {
            if is_quarantine_name_collision(error.kind()) {
                io::Error::new(
                    io::ErrorKind::ResourceBusy,
                    "a retained quarantine copy requires review before this source can be retried",
                )
            } else {
                error
            }
        })?;
    let write_result = (|| {
        file.write_all(bytes)?;
        file.flush()?;
        noter_platform::sync_file(&file)
    })();
    if let Err(error) = write_result {
        discard_created_entry(store, &destination, file);
        return Err(error);
    }
    Ok((destination, file))
}

fn quarantine_copy_name(
    path: &Path,
    identity: noter_platform::FileIdentity,
    bytes: &[u8],
) -> io::Result<String> {
    let name = path.file_name().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "a recovery source needs a name",
        )
    })?;
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"noter-quarantine-v1");
    #[cfg(unix)]
    let name_bytes = {
        use std::os::unix::ffi::OsStrExt;
        name.as_bytes().to_vec()
    };
    #[cfg(windows)]
    let name_bytes = {
        use std::os::windows::ffi::OsStrExt;
        name.encode_wide()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>()
    };
    #[cfg(not(any(unix, windows)))]
    let name_bytes = name.to_string_lossy().as_bytes().to_vec();
    let name_length = u64::try_from(name_bytes.len()).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "recovery source name is too long",
        )
    })?;
    hasher.update(&name_length.to_le_bytes());
    hasher.update(&name_bytes);
    hasher.update(&[u8::from(matches!(
        identity.quality(),
        noter_platform::IdentityQuality::Preferred
    ))]);
    hasher.update(&identity.volume().to_le_bytes());
    hasher.update(&identity.file().to_le_bytes());
    hasher.update(bytes);
    Ok(format!(
        "noter-quarantine-{}.rec",
        hasher.finalize().to_hex()
    ))
}

/// Best-effort removal of an entry this call just created. If the original
/// handle lacks deletion access, reopen the same named object for handle-bound
/// deletion only while its identity still matches.
fn discard_created_entry(store: &RecoveryStore, destination: &Path, file: File) {
    if noter_platform::delete_open_file(&file).is_ok() {
        return;
    }
    #[cfg(unix)]
    {
        let _ = store.entry_remove_if_identifies(destination, &file);
        drop(file);
    }
    #[cfg(not(unix))]
    {
        let Ok(facts) = noter_platform::file_facts(&file) else {
            return;
        };
        drop(file);
        let _ = store.windows_remove_if_named_identity(destination, facts.identity());
    }
}

fn verify_exact_bytes(file: &mut File, expected: &[u8]) -> io::Result<()> {
    file.seek(SeekFrom::Start(0))?;
    let mut buffer = vec![0_u8; 64 * 1024].into_boxed_slice();
    for expected_chunk in expected.chunks(buffer.len()) {
        file.read_exact(&mut buffer[..expected_chunk.len()])?;
        if buffer[..expected_chunk.len()] != *expected_chunk {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "quarantined recovery bytes did not verify",
            ));
        }
    }
    let mut trailing = [0_u8; 1];
    if file.read(&mut trailing)? != 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "quarantined recovery copy has trailing bytes",
        ));
    }
    Ok(())
}

fn delete_bound_candidate(
    store: &RecoveryStore,
    path: &Path,
    opened: &OpenedRecoveryCandidate,
) -> io::Result<()> {
    revalidate_path_identity(store, path, opened.facts, opened.encoded_len)?;
    let cleanup_file = store.entry_open_for_cleanup(path)?;
    if !file_binding_matches(
        noter_platform::file_facts(&cleanup_file)? == opened.facts,
        cleanup_file.metadata()?.len() == opened.encoded_len,
    ) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "recovery pathname changed before quarantine cleanup",
        ));
    }
    match noter_platform::delete_open_file(&cleanup_file) {
        Ok(()) => Ok(()),
        Err(error) => {
            if requires_path_delete_fallback(error.kind()) {
                delete_bound_candidate_unix_fallback(store, path, opened, cleanup_file)
            } else {
                Err(error)
            }
        }
    }
}

fn delete_bound_candidate_unix_fallback(
    store: &RecoveryStore,
    path: &Path,
    opened: &OpenedRecoveryCandidate,
    cleanup_file: File,
) -> io::Result<()> {
    revalidate_path_identity(store, path, opened.facts, opened.encoded_len)?;
    drop(cleanup_file);
    store.entry_remove_if_identifies(path, &opened.file)?;
    if noter_platform::file_facts(&opened.file)?.link_count() >= opened.facts.link_count() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "quarantine cleanup did not unlink the bound recovery object",
        ));
    }
    Ok(())
}

fn live_instance_from_path(path: &Path) -> Option<RecoveryInstanceId> {
    let name = path.file_name()?.to_str()?;
    let instance = name
        .strip_suffix(".live")
        .or_else(|| name.strip_suffix(".guard"))?;
    decode_hex16(instance).map(RecoveryInstanceId::new)
}

fn reconcile_recovery_instance_ids(
    path_instance: Option<RecoveryInstanceId>,
    header_instance: Option<RecoveryInstanceId>,
) -> Result<Option<RecoveryInstanceId>, ()> {
    match (path_instance, header_instance) {
        (Some(path_id), Some(header_id)) => {
            if path_id == header_id {
                Ok(Some(path_id))
            } else {
                Err(())
            }
        }
        (Some(instance_id), None) | (None, Some(instance_id)) => Ok(Some(instance_id)),
        (None, None) => Ok(None),
    }
}

fn recovery_artifact_instance(path: &Path) -> Option<RecoveryInstanceId> {
    keyed_temporary_instance(path).or_else(|| {
        let name = path.file_name()?.to_str()?;
        let instance = name.strip_suffix(".rec")?;
        decode_hex16(instance).map(RecoveryInstanceId::new)
    })
}

fn peek_recovery_instance(file: &File, encoded_len: u64) -> io::Result<Option<RecoveryInstanceId>> {
    const IDENTITY_HEADER_LEN: usize = 44;
    if encoded_len < u64::try_from(IDENTITY_HEADER_LEN).unwrap_or(u64::MAX) {
        return Ok(None);
    }
    let mut reader = file;
    reader.seek(SeekFrom::Start(0))?;
    let mut header = [0_u8; IDENTITY_HEADER_LEN];
    reader.read_exact(&mut header)?;
    if &header[..RECOVERY_MAGIC.len()] != RECOVERY_MAGIC {
        return Ok(None);
    }
    let schema = u32::from_le_bytes(
        header[8..12]
            .try_into()
            .expect("the recovery schema slice has four bytes"),
    );
    if !matches!(schema, 1 | RECOVERY_SCHEMA_VERSION) {
        return Ok(None);
    }
    let instance = header[28..44]
        .try_into()
        .expect("the recovery instance slice has sixteen bytes");
    Ok(Some(RecoveryInstanceId::new(instance)))
}

fn consider_offer(
    offers: &mut Vec<RecoveryOffer>,
    handle: RecoveryRecordHandle,
    omission_flags: &mut u8,
) {
    let mut candidate = RecoveryOffer {
        primary: Box::new(handle),
        superseded: Vec::new(),
        superseded_omitted: false,
    };

    if let Some(index) = offers
        .iter()
        .position(|offer| offer.primary.metadata == candidate.primary.metadata)
    {
        absorb_superseded(&mut offers[index], candidate);
        return;
    }

    while let Some(index) = offers.iter().position(|offer| {
        authenticated_same_instance_document(&candidate.primary.metadata, &offer.primary.metadata)
            && candidate.primary.metadata.revision() > offer.primary.metadata.revision()
    }) {
        let older = offers.remove(index);
        absorb_superseded(&mut candidate, older);
    }
    if let Some(index) = offers.iter().position(|offer| {
        authenticated_same_instance_document(&candidate.primary.metadata, &offer.primary.metadata)
            && offer.primary.metadata.revision() > candidate.primary.metadata.revision()
    }) {
        absorb_superseded(&mut offers[index], candidate);
        return;
    }

    while let Some(index) = offers.iter().position(|offer| {
        candidate
            .primary
            .metadata
            .directly_supersedes(&offer.primary.metadata)
    }) {
        let older = offers.remove(index);
        absorb_superseded(&mut candidate, older);
    }
    if let Some(index) = offers.iter().position(|offer| {
        offer
            .primary
            .metadata
            .directly_supersedes(&candidate.primary.metadata)
    }) {
        absorb_superseded(&mut offers[index], candidate);
        return;
    }
    if offers.len() < MAX_STARTUP_RECOVERY_OFFERS {
        offers.push(candidate);
    } else {
        *omission_flags |= OFFERS_OMITTED;
    }
}

fn same_instance_document(
    left: &ValidatedRecoveryMetadata,
    right: &ValidatedRecoveryMetadata,
) -> bool {
    left.instance_id() == right.instance_id() && left.document_id() == right.document_id()
}

fn authenticated_same_instance_document(
    left: &ValidatedRecoveryMetadata,
    right: &ValidatedRecoveryMetadata,
) -> bool {
    left.schema_version() == RECOVERY_SCHEMA_VERSION
        && right.schema_version() == RECOVERY_SCHEMA_VERSION
        && same_instance_document(left, right)
}

fn push_superseded(offer: &mut RecoveryOffer, handle: RecoveryRecordHandle) {
    if offer.superseded.len() < MAX_SUPERSEDED_RECOVERY_HANDLES {
        offer.superseded.push(handle);
    } else {
        offer.superseded_omitted = true;
    }
}

fn absorb_superseded(target: &mut RecoveryOffer, older: RecoveryOffer) {
    for handle in older.superseded {
        push_superseded(target, handle);
    }
    push_superseded(target, *older.primary);
    target.superseded_omitted |= older.superseded_omitted;
}

fn offer_sort_key(offer: &RecoveryOffer) -> ([u8; 16], [u8; 16], &Path) {
    (
        offer.metadata().document_id().as_bytes(),
        offer.metadata().instance_id().as_bytes(),
        &offer.primary.path,
    )
}

fn validate_and_lock_live_file(file: File) -> io::Result<(File, noter_platform::FileFacts)> {
    let metadata = file.metadata()?;
    let facts = noter_platform::file_facts(&file)?;
    if !valid_live_file_shape(metadata.is_file(), facts.link_count()) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "recovery live lease is not a private regular file",
        ));
    }
    file.try_lock().map_err(|error| match error {
        TryLockError::WouldBlock => live_lease_busy_error(),
        TryLockError::Error(error) => error,
    })?;
    Ok((file, facts))
}

fn acquire_live_file(store: &RecoveryStore, path: &Path) -> io::Result<LockedLiveFile> {
    let file = match store.entry_create_private_new(path) {
        Ok(file) => file,
        Err(error) => match error.kind() {
            io::ErrorKind::AlreadyExists => store.entry_open_for_cleanup(path)?,
            _ => return Err(error),
        },
    };
    let (file, facts) = validate_and_lock_live_file(file)?;
    Ok(LockedLiveFile { file, facts })
}

fn probe_live_path(store: &RecoveryStore, path: &Path) -> io::Result<Option<bool>> {
    let file = match store.entry_open_existing(path) {
        Ok(file) => file,
        Err(error) => match error.kind() {
            io::ErrorKind::NotFound => return Ok(None),
            _ => return Err(error),
        },
    };
    let metadata = file.metadata()?;
    let facts = noter_platform::file_facts(&file)?;
    if !valid_live_file_shape(metadata.is_file(), facts.link_count()) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "recovery live lease is not a private regular file",
        ));
    }
    match file.try_lock() {
        Ok(()) => Ok(Some(false)),
        Err(TryLockError::WouldBlock) => Ok(Some(true)),
        Err(TryLockError::Error(error)) => Err(error),
    }
}

const fn valid_live_file_shape(is_file: bool, link_count: u64) -> bool {
    is_file && link_count == 1
}

fn live_lease_busy_error() -> io::Error {
    io::Error::new(
        io::ErrorKind::ResourceBusy,
        "recovery live lease is held by another Noter window",
    )
}

fn classify_nonbusy_lease_error(error: io::Error, observed_live: bool) -> io::Error {
    if observed_live {
        live_lease_busy_error()
    } else {
        error
    }
}

fn classify_live_lease_acquisition_error(
    error: io::Error,
    observe_live: impl FnOnce() -> bool,
) -> io::Error {
    match error.kind() {
        io::ErrorKind::ResourceBusy => error,
        _ => classify_nonbusy_lease_error(error, observe_live()),
    }
}

const fn is_quarantine_name_collision(kind: io::ErrorKind) -> bool {
    matches!(kind, io::ErrorKind::AlreadyExists)
}

const fn requires_path_delete_fallback(kind: io::ErrorKind) -> bool {
    matches!(kind, io::ErrorKind::Unsupported)
}

fn remove_file_if_present(store: &RecoveryStore, path: &Path) -> io::Result<()> {
    match store.entry_remove(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

fn startup_entry_is_file(store: &RecoveryStore, path: &Path) -> io::Result<Option<bool>> {
    classify_startup_entry(store.entry_is_file(path))
}

fn classify_startup_entry(result: io::Result<bool>) -> io::Result<Option<bool>> {
    match result {
        Ok(is_file) => Ok(Some(is_file)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn retain_quarantine_result(scan: &mut RecoveryStartupScan, entry: RecoveryScanEntry) {
    if scan.entries.len() < MAX_STARTUP_QUARANTINE_RESULTS {
        scan.entries.push(entry);
    } else {
        scan.quarantine_results_omitted = scan.quarantine_results_omitted.saturating_add(1);
    }
}

fn advance_scan_byte_budget(consumed: u64, next: u64) -> Option<u64> {
    consumed
        .checked_add(next)
        .filter(|total| *total <= MAX_STARTUP_RECOVERY_BYTES)
}

struct OpenedRecoveryCandidate {
    file: File,
    facts: noter_platform::FileFacts,
    encoded_len: u64,
}

#[derive(Debug)]
enum OpenRecoveryCandidateFailure {
    Missing,
    Inaccessible(io::Error),
    Invalid(RecoveryQuarantineReason),
}

fn classify_recovery_candidate_io(error: io::Error) -> OpenRecoveryCandidateFailure {
    if error.kind() == io::ErrorKind::NotFound {
        OpenRecoveryCandidateFailure::Missing
    } else {
        OpenRecoveryCandidateFailure::Inaccessible(error)
    }
}

fn open_recovery_candidate(
    store: &RecoveryStore,
    path: &Path,
) -> Result<OpenedRecoveryCandidate, OpenRecoveryCandidateFailure> {
    let file = store
        .entry_open_existing(path)
        .map_err(classify_recovery_candidate_io)?;
    let metadata = file.metadata().map_err(classify_recovery_candidate_io)?;
    if !metadata.is_file() {
        return Err(OpenRecoveryCandidateFailure::Invalid(
            RecoveryQuarantineReason::Truncated,
        ));
    }
    if exceeds_recovery_file_bound(metadata.len()) {
        return Err(OpenRecoveryCandidateFailure::Invalid(
            RecoveryQuarantineReason::ContentTooLarge,
        ));
    }
    let facts = noter_platform::file_facts(&file).map_err(classify_recovery_candidate_io)?;
    if facts.link_count() != 1 {
        return Err(OpenRecoveryCandidateFailure::Invalid(
            RecoveryQuarantineReason::Truncated,
        ));
    }
    Ok(OpenedRecoveryCandidate {
        file,
        facts,
        encoded_len: metadata.len(),
    })
}

fn read_bound_open_file(
    file: &File,
    expected_facts: noter_platform::FileFacts,
    expected_len: u64,
) -> io::Result<Vec<u8>> {
    if !file_binding_matches(
        noter_platform::file_facts(file)? == expected_facts,
        file.metadata()?.len() == expected_len,
    ) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "recovery artifact changed before validation",
        ));
    }
    let mut reader = file;
    reader.seek(SeekFrom::Start(0))?;
    let mut bytes = Vec::with_capacity(
        usize::try_from(expected_len)
            .unwrap_or(0)
            .min(usize::try_from(MAX_RECOVERY_FILE_BYTES).unwrap_or(usize::MAX)),
    );
    reader
        .take(MAX_RECOVERY_FILE_BYTES.saturating_add(1))
        .read_to_end(&mut bytes)?;
    if exceeds_recovery_file_bound(u64::try_from(bytes.len()).unwrap_or(u64::MAX)) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "recovery artifact exceeded the read bound",
        ));
    }
    if !complete_bound_read_matches(
        u64::try_from(bytes.len()).unwrap_or(u64::MAX) == expected_len,
        noter_platform::file_facts(file)? == expected_facts,
        file.metadata()?.len() == expected_len,
    ) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "recovery artifact changed during validation",
        ));
    }
    Ok(bytes)
}

fn revalidate_path_identity(
    store: &RecoveryStore,
    path: &Path,
    expected_facts: noter_platform::FileFacts,
    expected_len: u64,
) -> io::Result<()> {
    require_same_artifact(
        &store.entry_open_existing(path)?,
        expected_facts,
        expected_len,
    )
}

fn require_same_artifact(
    path_file: &File,
    expected_facts: noter_platform::FileFacts,
    expected_len: u64,
) -> io::Result<()> {
    if !file_binding_matches(
        noter_platform::file_facts(path_file)? == expected_facts,
        path_file.metadata()?.len() == expected_len,
    ) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "recovery pathname no longer identifies the validated artifact",
        ));
    }
    Ok(())
}

const fn exceeds_recovery_file_bound(encoded_len: u64) -> bool {
    encoded_len > MAX_RECOVERY_FILE_BYTES
}

const fn file_binding_matches(facts_match: bool, length_matches: bool) -> bool {
    facts_match && length_matches
}

const fn complete_bound_read_matches(
    bytes_read_match: bool,
    facts_match: bool,
    length_matches: bool,
) -> bool {
    bytes_read_match && facts_match && length_matches
}

#[cfg(test)]
const fn reconciled_cleanup_state_is_exact(
    destination_matches: bool,
    stage_matches_or_is_absent: bool,
    backup_matches_or_is_absent: bool,
) -> bool {
    destination_matches && stage_matches_or_is_absent && backup_matches_or_is_absent
}

fn require_matching_claim(
    handle: &RecoveryRecordHandle,
    claim: &RecoveryInstanceClaim,
) -> io::Result<()> {
    if claim.lease.instance_id != handle.metadata.instance_id() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "recovery instance claim does not match the artifact",
        ));
    }
    Ok(())
}

fn load_bound_record(
    store: &RecoveryStore,
    handle: &RecoveryRecordHandle,
) -> io::Result<ValidatedRecoveryRecord> {
    let bytes = read_bound_open_file(&handle.file, handle.facts, handle.encoded_len)?;
    revalidate_path_identity(store, &handle.path, handle.facts, handle.encoded_len)?;
    let RecoveryStartupDisposition::Offer(record) = validate_recovery_record(&bytes) else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "recovery offer no longer validates",
        ));
    };
    if record.metadata() != &handle.metadata {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "recovery offer changed after startup validation",
        ));
    }
    Ok(record)
}

fn delete_bound_record(store: &RecoveryStore, handle: RecoveryRecordHandle) -> io::Result<()> {
    let cleanup_file = store.entry_open_for_cleanup(&handle.path)?;
    if !file_binding_matches(
        noter_platform::file_facts(&cleanup_file)? == handle.facts,
        cleanup_file.metadata()?.len() == handle.encoded_len,
    ) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "recovery pathname changed before exact cleanup",
        ));
    }
    match noter_platform::delete_open_file(&cleanup_file) {
        Ok(()) => {
            drop(cleanup_file);
            drop(handle);
            Ok(())
        }
        Err(error) => {
            if requires_path_delete_fallback(error.kind()) {
                delete_bound_record_unix_fallback(store, &handle, cleanup_file)
            } else {
                Err(error)
            }
        }
    }
}

fn delete_bound_record_unix_fallback(
    store: &RecoveryStore,
    handle: &RecoveryRecordHandle,
    cleanup_file: File,
) -> io::Result<()> {
    revalidate_path_identity(store, &handle.path, handle.facts, handle.encoded_len)?;
    drop(cleanup_file);
    store.entry_remove_if_identifies(&handle.path, &handle.file)?;
    if noter_platform::file_facts(&handle.file)?.link_count() >= handle.facts.link_count() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "recovery pathname cleanup did not unlink the validated object",
        ));
    }
    Ok(())
}

fn delete_claimed_live_path(
    store: &RecoveryStore,
    path: &Path,
    lease: &File,
    expected_facts: noter_platform::FileFacts,
) -> io::Result<()> {
    match noter_platform::delete_open_file(lease) {
        Ok(()) => Ok(()),
        Err(error) => {
            if requires_path_delete_fallback(error.kind()) {
                if !live_lease_facts_match(noter_platform::file_facts(lease)?, expected_facts) {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "recovery live lease changed while its claim was held",
                    ));
                }
                delete_claimed_live_path_unix_fallback(store, path, lease, expected_facts)
            } else {
                Err(error)
            }
        }
    }
}

fn delete_claimed_live_path_unix_fallback(
    store: &RecoveryStore,
    path: &Path,
    lease: &File,
    expected_facts: noter_platform::FileFacts,
) -> io::Result<()> {
    let path_file = match store.entry_open_existing(path) {
        Ok(file) => file,
        Err(error) => match error.kind() {
            io::ErrorKind::NotFound => return Ok(()),
            _ => return Err(error),
        },
    };
    if !live_lease_facts_match(noter_platform::file_facts(&path_file)?, expected_facts) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "recovery live pathname changed before claim cleanup",
        ));
    }
    drop(path_file);
    store.entry_remove_if_identifies(path, lease)?;
    if noter_platform::file_facts(lease)?.link_count() >= expected_facts.link_count() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "recovery live claim cleanup did not unlink the claimed object",
        ));
    }
    Ok(())
}

fn delete_locked_live_path(
    store: &RecoveryStore,
    path: &Path,
    locked: &LockedLiveFile,
) -> io::Result<()> {
    delete_claimed_live_path(store, path, &locked.file, locked.facts)
}

fn live_lease_facts_match(
    actual: noter_platform::FileFacts,
    expected: noter_platform::FileFacts,
) -> bool {
    stable_live_lease_binding_matches(
        actual.identity() == expected.identity(),
        actual.link_count() == expected.link_count(),
    )
}

const fn stable_live_lease_binding_matches(
    identity_matches: bool,
    link_count_matches: bool,
) -> bool {
    identity_matches && link_count_matches
}

#[cfg(any(windows, test))]
#[derive(Clone, Copy)]
enum TemporaryArtifactKind {
    Stage,
    Backup,
}

#[cfg(any(windows, test))]
impl TemporaryArtifactKind {
    const fn extension(self) -> &'static str {
        match self {
            Self::Stage => "stage",
            Self::Backup => "backup",
        }
    }
}

#[cfg(unix)]
fn write_atomic_private_unix(
    store: &RecoveryStore,
    destination: &Path,
    instance_id: RecoveryInstanceId,
    bytes: &[u8],
) -> io::Result<()> {
    write_atomic_private_unix_with(
        store,
        destination,
        instance_id,
        bytes,
        |_| Ok(()),
        #[cfg(test)]
        || Ok(()),
    )
}

#[cfg(unix)]
fn write_atomic_private_unix_with(
    store: &RecoveryStore,
    destination: &Path,
    instance_id: RecoveryInstanceId,
    bytes: &[u8],
    before_commit: impl FnOnce(&Path) -> io::Result<()>,
    #[cfg(test)] before_parent_sync: impl FnOnce() -> io::Result<()>,
) -> io::Result<()> {
    let (directory, name) = store.unix_bound_entry(destination)?;
    let parent = directory.path();
    let commit_parent = directory.commit_parent(name)?;
    let stage = unix_recovery_stage_path(parent, instance_id);
    let mut file = commit_parent.create_private_new(&stage).map_err(|error| {
        if error.kind() == io::ErrorKind::AlreadyExists {
            io::Error::new(
                io::ErrorKind::ResourceBusy,
                "a retained recovery stage requires startup review before persistence can retry",
            )
        } else {
            error
        }
    })?;
    file.write_all(bytes)?;
    file.flush()?;
    noter_platform::sync_file(&file)?;
    before_commit(&stage)?;

    // Keep the exact stage object open until the consuming descriptor-relative
    // rename completes. Any failure after exclusive creation deliberately
    // retains the bounded keyed artifact for startup review; pathname cleanup
    // cannot be made exact on Unix after a concurrent basename rebind.
    let receipt = commit_parent.replace_existing_consuming(&stage, &file)?;
    drop(file);
    let (_outcome, parent_sync) = receipt.into_parts();
    #[cfg(test)]
    before_parent_sync()?;
    parent_sync.sync().map(|_| ())
}

#[cfg(unix)]
fn unix_recovery_stage_path(parent: &Path, instance_id: RecoveryInstanceId) -> PathBuf {
    // One reserved slot bounds every post-create failure to one retained stage
    // per instance. Reusing or deleting an existing pathname cannot be made
    // exact after a rebind, so a later retry reports ResourceBusy until bounded
    // startup review or explicit owned-artifact cleanup handles the artifact.
    parent.join(format!(
        ".noter-recovery-{}-00000000000000000000000000000000.stage",
        hex16(&instance_id.as_bytes())
    ))
}

#[cfg(windows)]
fn write_atomic_private_windows(
    store: &RecoveryStore,
    destination: &Path,
    instance_id: RecoveryInstanceId,
    bytes: &[u8],
) -> io::Result<()> {
    write_atomic_private_windows_bound_with(
        store,
        destination,
        instance_id,
        bytes,
        |_, directory| directory.sync().map(|_| ()),
    )
}

#[cfg(windows)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum WindowsRecoveryBarrier {
    Backup,
    Stage,
    Cleanup,
}

#[cfg(windows)]
fn write_atomic_private_windows_bound_with(
    store: &RecoveryStore,
    destination: &Path,
    instance_id: RecoveryInstanceId,
    bytes: &[u8],
    mut barrier: impl FnMut(WindowsRecoveryBarrier, &WindowsRecoveryDirectory) -> io::Result<()>,
) -> io::Result<()> {
    let (directory, destination_name) = store.windows_bound_entry(destination)?;
    WindowsRecoveryEntryName::new(destination_name)?;
    let stage_path =
        exclusive_stage_path(directory.path(), instance_id, TemporaryArtifactKind::Stage)?;
    let backup_path =
        exclusive_stage_path(directory.path(), instance_id, TemporaryArtifactKind::Backup)?;
    let (_, stage_name) = store.windows_bound_entry(&stage_path)?;
    let (_, backup_name) = store.windows_bound_entry(&backup_path)?;
    let access = WindowsRecoveryArtifactAccess::Bound(store);
    let initial = inspect_windows_recovery_artifact(access, destination)?;

    let mut created = store.entry_create_private_new(&stage_path)?;
    created.write_all(bytes)?;
    created.flush()?;
    noter_platform::sync_file(&created)?;
    let intended = observe_windows_recovery_artifact(access, &stage_path, &created)?;
    if !requested_windows_stage_matches(intended, bytes)? {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "recovery stage differs from the requested snapshot",
        ));
    }
    drop(created);

    let stage = directory.open_for_bound_replacement(stage_name)?;
    if observe_windows_recovery_artifact(access, &stage_path, &stage)? != intended {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "recovery stage changed before installation",
        ));
    }
    let predecessor =
        classify_windows_predecessor_open(directory.open_for_bound_replacement(destination_name))?;
    let Some(predecessor) = predecessor else {
        if initial.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "recovery predecessor disappeared before installation",
            ));
        }
        let _ = directory
            .install_new_from_open(&stage, destination_name)?
            .into_parts();
        barrier(WindowsRecoveryBarrier::Stage, directory)?;
        return Ok(());
    };
    let predecessor_observation =
        observe_windows_recovery_artifact(access, destination, &predecessor)?;
    if initial != Some(predecessor_observation) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "recovery predecessor changed before replacement",
        ));
    }

    // The first barrier makes the predecessor's private backup durable before
    // the new record can take its canonical name. Failures before cleanup
    // retain both snapshots for startup review.
    let _ = directory
        .install_new_from_open(&predecessor, backup_name)?
        .into_parts();
    barrier(WindowsRecoveryBarrier::Backup, directory)?;
    let _ = directory
        .install_new_from_open(&stage, destination_name)?
        .into_parts();
    barrier(WindowsRecoveryBarrier::Stage, directory)?;

    let installed = observe_windows_recovery_artifact(access, destination, &stage)?;
    let backed_up = observe_windows_recovery_artifact(access, &backup_path, &predecessor)?;
    if !windows_replacement_observations_match(
        installed,
        intended,
        backed_up,
        predecessor_observation,
    ) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "recovery record changed after replacement",
        ));
    }
    noter_platform::delete_open_file(&predecessor)?;
    drop(predecessor);
    barrier(WindowsRecoveryBarrier::Cleanup, directory)
}

#[cfg(windows)]
fn classify_windows_predecessor_open(result: io::Result<File>) -> io::Result<Option<File>> {
    match result {
        Ok(file) => Ok(Some(file)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

#[cfg(windows)]
fn windows_replacement_observations_match(
    installed: RecoveryArtifactObservation,
    intended: RecoveryArtifactObservation,
    backed_up: RecoveryArtifactObservation,
    predecessor: RecoveryArtifactObservation,
) -> bool {
    installed == intended && backed_up == predecessor
}

#[cfg(all(windows, test))]
fn write_atomic_private_windows_with(
    destination: &Path,
    instance_id: RecoveryInstanceId,
    bytes: &[u8],
    replace: impl FnOnce(
        &Path,
        &Path,
        Option<&Path>,
    ) -> io::Result<CommitReceipt<ReplaceExistingOutcome>>,
) -> io::Result<()> {
    write_atomic_private_with_sync(
        destination,
        instance_id,
        bytes,
        replace,
        RecoveryParentSync::sync,
    )
}

#[cfg(test)]
fn write_atomic_private_with_sync(
    destination: &Path,
    instance_id: RecoveryInstanceId,
    bytes: &[u8],
    replace: impl FnOnce(
        &Path,
        &Path,
        Option<&Path>,
    ) -> io::Result<CommitReceipt<ReplaceExistingOutcome>>,
    sync_parent: impl FnOnce(RecoveryParentSync) -> io::Result<noter_platform::ParentSyncOutcome>,
) -> io::Result<()> {
    write_atomic_private_with_sync_and_create(
        RecoveryWriteRequest {
            destination,
            instance_id,
            bytes,
        },
        #[cfg(windows)]
        WindowsRecoveryArtifactAccess::PathOnly,
        noter_platform::create_private_new_file,
        |_, stage, destination| noter_platform::install_new(stage, destination),
        replace,
        sync_parent,
    )
}

#[cfg(test)]
fn write_atomic_private_with_sync_and_create(
    request: RecoveryWriteRequest<'_>,
    #[cfg(windows)] access: WindowsRecoveryArtifactAccess<'_>,
    create: impl FnOnce(&Path) -> io::Result<File>,
    install: impl FnOnce(&File, &Path, &Path) -> io::Result<CommitReceipt<InstallNewOutcome>>,
    replace: impl FnOnce(
        &Path,
        &Path,
        Option<&Path>,
    ) -> io::Result<CommitReceipt<ReplaceExistingOutcome>>,
    sync_parent: impl FnOnce(RecoveryParentSync) -> io::Result<noter_platform::ParentSyncOutcome>,
) -> io::Result<()> {
    let RecoveryWriteRequest {
        destination,
        instance_id,
        bytes,
    } = request;
    let parent = destination.parent().unwrap_or_else(|| Path::new("."));

    let stage = exclusive_stage_path(parent, instance_id, TemporaryArtifactKind::Stage)?;
    let backup = exclusive_stage_path(parent, instance_id, TemporaryArtifactKind::Backup)?;
    let write_result = commit_staged_record_with(
        RecoveryStagedPaths {
            stage: &stage,
            destination,
            backup: &backup,
        },
        bytes,
        #[cfg(windows)]
        access,
        create,
        install,
        replace,
    );

    // Every post-create failure retains only the deterministic per-instance
    // slots. Pathname cleanup could remove a rebound object, while the next
    // attempt will fail with ResourceBusy before creating another artifact.
    let success = match write_result {
        Ok(success) => success,
        Err(failure) => return Err(failure.error),
    };
    sync_parent(success.parent_sync).map(|_| ())
}

#[cfg(test)]
#[derive(Debug)]
enum RecoveryParentSync {
    Bound(noter_platform::ParentSyncReceipt),
    #[cfg(windows)]
    UnsupportedAfterReconciliation,
}

#[cfg(test)]
#[derive(Debug)]
struct RecoveryCommitSuccess {
    parent_sync: RecoveryParentSync,
}

#[cfg(test)]
impl RecoveryCommitSuccess {
    const fn clean(parent_sync: RecoveryParentSync) -> Self {
        Self { parent_sync }
    }
}

#[cfg(test)]
impl RecoveryParentSync {
    const fn bound(receipt: noter_platform::ParentSyncReceipt) -> Self {
        Self::Bound(receipt)
    }

    fn sync(self) -> io::Result<noter_platform::ParentSyncOutcome> {
        match self {
            Self::Bound(receipt) => receipt.sync(),
            #[cfg(windows)]
            Self::UnsupportedAfterReconciliation => {
                Ok(noter_platform::ParentSyncOutcome::Unsupported)
            }
        }
    }
}

#[cfg(test)]
#[derive(Debug)]
struct RecoveryCommitFailure {
    error: io::Error,
}

#[cfg(test)]
#[derive(Clone, Copy)]
struct RecoveryWriteRequest<'a> {
    destination: &'a Path,
    instance_id: RecoveryInstanceId,
    bytes: &'a [u8],
}

#[cfg(test)]
#[derive(Clone, Copy)]
struct RecoveryStagedPaths<'a> {
    stage: &'a Path,
    destination: &'a Path,
    backup: &'a Path,
}

#[cfg(test)]
impl RecoveryCommitFailure {
    #[cfg(windows)]
    const fn preserve_windows_artifacts(error: io::Error) -> Self {
        Self { error }
    }
}

#[cfg(test)]
impl From<io::Error> for RecoveryCommitFailure {
    fn from(error: io::Error) -> Self {
        Self { error }
    }
}

#[cfg(test)]
fn commit_staged_record_with(
    paths: RecoveryStagedPaths<'_>,
    bytes: &[u8],
    #[cfg(windows)] access: WindowsRecoveryArtifactAccess<'_>,
    create: impl FnOnce(&Path) -> io::Result<File>,
    install: impl FnOnce(&File, &Path, &Path) -> io::Result<CommitReceipt<InstallNewOutcome>>,
    replace: impl FnOnce(
        &Path,
        &Path,
        Option<&Path>,
    ) -> io::Result<CommitReceipt<ReplaceExistingOutcome>>,
) -> Result<RecoveryCommitSuccess, RecoveryCommitFailure> {
    let RecoveryStagedPaths {
        stage,
        destination,
        backup: _,
    } = paths;
    let mut file = create(stage)?;
    file.write_all(bytes)?;
    file.flush()?;
    noter_platform::sync_file(&file)?;
    #[cfg(windows)]
    let intended = {
        let observed = observe_windows_recovery_artifact(access, stage, &file)?;
        if !requested_windows_stage_matches(observed, bytes)? {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "recovery stage differs from the requested snapshot",
            )
            .into());
        }
        IntendedWindowsRecoveryContent::from_observation(observed)
    };

    if destination.exists() {
        drop(file);
        finish_replace_with(
            paths,
            #[cfg(windows)]
            access,
            #[cfg(windows)]
            intended,
            replace,
        )
    } else {
        let install_result = install(&file, stage, destination);
        drop(file);
        match install_result {
            Ok(receipt) => {
                let (_outcome, parent_sync) = receipt.into_parts();
                // A platform fallback may retain one keyed hard-link stage.
                // Retaining it is safer than unlinking a basename that could
                // have rebound after the commit; bounded recovery review and
                // owned-artifact cleanup already recognize this exact name.
                Ok(RecoveryCommitSuccess::clean(RecoveryParentSync::bound(
                    parent_sync,
                )))
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                // A concurrent install won the destination. Replace that file
                // with this staged snapshot instead of reporting success without
                // committing these bytes.
                finish_replace_with(
                    paths,
                    #[cfg(windows)]
                    access,
                    #[cfg(windows)]
                    intended,
                    replace,
                )
            }
            Err(error) => Err(error.into()),
        }
    }
}

#[cfg(test)]
fn finish_replace_with(
    paths: RecoveryStagedPaths<'_>,
    #[cfg(windows)] access: WindowsRecoveryArtifactAccess<'_>,
    #[cfg(windows)] intended: IntendedWindowsRecoveryContent,
    replace: impl FnOnce(
        &Path,
        &Path,
        Option<&Path>,
    ) -> io::Result<CommitReceipt<ReplaceExistingOutcome>>,
) -> Result<RecoveryCommitSuccess, RecoveryCommitFailure> {
    let RecoveryStagedPaths {
        stage,
        destination,
        backup,
    } = paths;
    #[cfg(windows)]
    let stage_observation = inspect_windows_recovery_artifact(access, stage)?.ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            "recovery stage disappeared before replacement",
        )
    })?;
    #[cfg(windows)]
    if !intended.matches(stage_observation) {
        let cause = io::Error::new(
            io::ErrorKind::InvalidData,
            "recovery stage changed before replacement",
        );
        return Err(uncertain_windows_recovery_failure(
            stage,
            backup,
            &cause,
            "the recovery stage no longer identifies the intended snapshot",
        ));
    }
    #[cfg(windows)]
    let expected = inspect_windows_recovery_artifact(access, destination)?.ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            "recovery destination disappeared before replacement",
        )
    })?;

    match replace(stage, destination, Some(backup)) {
        Ok(receipt) => {
            let (outcome, parent_sync) = receipt.into_parts();
            match outcome {
                ReplaceExistingOutcome::Clean => {
                    #[cfg(windows)]
                    {
                        let success = io::Error::other("recovery replacement reported success");
                        finalize_reconciled_windows_recovery(
                            access, paths, intended, expected, &success, true,
                        )?;
                        Ok(RecoveryCommitSuccess::clean(RecoveryParentSync::bound(
                            parent_sync,
                        )))
                    }
                    #[cfg(not(windows))]
                    {
                        Ok(RecoveryCommitSuccess::clean(RecoveryParentSync::bound(
                            parent_sync,
                        )))
                    }
                }
                ReplaceExistingOutcome::DisplacedDestination => {
                    // Injected or non-Unix exchange implementations may retain
                    // a predecessor. Never unlink that basename after returning
                    // from the atomic operation because it may have rebound.
                    Ok(RecoveryCommitSuccess::clean(RecoveryParentSync::bound(
                        parent_sync,
                    )))
                }
            }
        }
        Err(error) => {
            #[cfg(windows)]
            return reconcile_windows_recovery_replace(access, paths, intended, expected, error)
                .map(RecoveryCommitSuccess::clean);
            #[cfg(not(windows))]
            Err(error.into())
        }
    }
}

#[cfg(windows)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct RecoveryArtifactObservation {
    identity: noter_platform::FileIdentity,
    fingerprint: ContentFingerprint,
    length: u64,
}

#[cfg(all(windows, test))]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct IntendedWindowsRecoveryContent {
    observation: RecoveryArtifactObservation,
}

#[cfg(all(windows, test))]
impl IntendedWindowsRecoveryContent {
    const fn from_observation(observation: RecoveryArtifactObservation) -> Self {
        Self { observation }
    }

    fn matches(self, actual: RecoveryArtifactObservation) -> bool {
        self.observation == actual
    }
}

#[cfg(windows)]
fn requested_windows_stage_matches(
    observed: RecoveryArtifactObservation,
    bytes: &[u8],
) -> io::Result<bool> {
    let length = u64::try_from(bytes.len()).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "recovery record length is too large",
        )
    })?;
    Ok(observed.length == length && observed.fingerprint == ContentFingerprint::from_bytes(bytes))
}

#[cfg(windows)]
#[derive(Clone, Copy)]
enum WindowsRecoveryArtifactAccess<'a> {
    Bound(&'a RecoveryStore),
    #[cfg(test)]
    PathOnly,
}

#[cfg(windows)]
impl WindowsRecoveryArtifactAccess<'_> {
    fn open_existing(self, path: &Path) -> io::Result<File> {
        match self {
            Self::Bound(store) => store.entry_open_existing(path),
            #[cfg(test)]
            Self::PathOnly => noter_platform::open_existing_no_follow(path),
        }
    }

    #[cfg(test)]
    fn open_for_cleanup(self, path: &Path) -> io::Result<File> {
        match self {
            Self::Bound(store) => store.entry_open_for_cleanup(path),
            #[cfg(test)]
            Self::PathOnly => noter_platform::open_for_cleanup(path),
        }
    }

    fn open_for_ratification(self, path: &Path) -> io::Result<File> {
        match self {
            Self::Bound(store) => {
                let (directory, name) = store.windows_bound_entry(path)?;
                directory.open_for_reconciliation(name)
            }
            #[cfg(test)]
            Self::PathOnly => noter_platform::open_for_reconciliation(path),
        }
    }

    #[cfg(test)]
    fn install_new_from_verified_stage(
        self,
        stage: &Path,
        destination: &Path,
        artifact: &OpenRecoveryArtifact,
    ) -> io::Result<CommitReceipt<InstallNewOutcome>> {
        match self {
            Self::Bound(store) => {
                let (stage_directory, _) = store.windows_bound_entry(stage)?;
                let (destination_directory, name) = store.windows_bound_entry(destination)?;
                if !std::ptr::eq(stage_directory, destination_directory) {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "the recovery stage and destination must share a bound directory",
                    ));
                }
                destination_directory.install_new_from_open(&artifact.file, name)
            }
            #[cfg(test)]
            Self::PathOnly => noter_platform::install_new(stage, destination),
        }
    }
}

#[cfg(windows)]
fn inspect_windows_recovery_artifact(
    access: WindowsRecoveryArtifactAccess<'_>,
    path: &Path,
) -> io::Result<Option<RecoveryArtifactObservation>> {
    let file = match access.open_for_ratification(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    observe_windows_recovery_artifact(access, path, &file).map(Some)
}

#[cfg(all(windows, test))]
#[derive(Debug)]
struct OpenRecoveryArtifact {
    file: File,
    observation: RecoveryArtifactObservation,
}

#[cfg(all(windows, test))]
fn open_windows_recovery_artifact_for_cleanup(
    access: WindowsRecoveryArtifactAccess<'_>,
    path: &Path,
) -> io::Result<Option<OpenRecoveryArtifact>> {
    let file = match access.open_for_cleanup(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let observation = observe_windows_recovery_artifact(access, path, &file)?;
    Ok(Some(OpenRecoveryArtifact { file, observation }))
}

#[cfg(all(windows, test))]
fn open_windows_recovery_artifact_for_ratification(
    access: WindowsRecoveryArtifactAccess<'_>,
    path: &Path,
) -> io::Result<Option<OpenRecoveryArtifact>> {
    let file = match access.open_for_ratification(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let observation = observe_windows_recovery_artifact(access, path, &file)?;
    Ok(Some(OpenRecoveryArtifact { file, observation }))
}

#[cfg(all(windows, test))]
fn delete_verified_windows_recovery_artifact(artifact: OpenRecoveryArtifact) -> io::Result<()> {
    noter_platform::delete_open_file(&artifact.file)?;
    drop(artifact.file);
    Ok(())
}

#[cfg(windows)]
fn observe_windows_recovery_artifact(
    access: WindowsRecoveryArtifactAccess<'_>,
    path: &Path,
    file: &File,
) -> io::Result<RecoveryArtifactObservation> {
    let metadata = file.metadata()?;
    let facts = noter_platform::file_facts(file)?;
    if !metadata.is_file() || facts.link_count() != 1 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "recovery replacement candidate is not a private regular file",
        ));
    }
    if exceeds_recovery_file_bound(metadata.len()) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "recovery replacement candidate exceeds the supported size",
        ));
    }

    let fingerprint = fingerprint_bound_open_windows_file(file, facts, metadata.len())?;
    require_same_artifact(&access.open_existing(path)?, facts, metadata.len())?;
    Ok(RecoveryArtifactObservation {
        identity: facts.identity(),
        fingerprint,
        length: metadata.len(),
    })
}

#[cfg(windows)]
fn fingerprint_bound_open_windows_file(
    file: &File,
    expected_facts: noter_platform::FileFacts,
    expected_len: u64,
) -> io::Result<ContentFingerprint> {
    if !file_binding_matches(
        noter_platform::file_facts(file)? == expected_facts,
        file.metadata()?.len() == expected_len,
    ) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "recovery replacement candidate changed before validation",
        ));
    }

    let read_limit = MAX_RECOVERY_FILE_BYTES.checked_add(1).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "recovery replacement read bound cannot be represented",
        )
    })?;
    let mut reader = file;
    reader.seek(SeekFrom::Start(0))?;
    let mut bounded = reader.take(read_limit);
    let fingerprint = ContentFingerprint::from_reader(&mut bounded)?;
    let bytes_read = read_limit.saturating_sub(bounded.limit());
    if !complete_bound_read_matches(
        bytes_read == expected_len,
        noter_platform::file_facts(file)? == expected_facts,
        file.metadata()?.len() == expected_len,
    ) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "recovery replacement candidate changed during validation",
        ));
    }
    Ok(fingerprint)
}

#[cfg(all(windows, test))]
fn reconcile_windows_recovery_replace(
    access: WindowsRecoveryArtifactAccess<'_>,
    paths: RecoveryStagedPaths<'_>,
    intended: IntendedWindowsRecoveryContent,
    expected: RecoveryArtifactObservation,
    platform_error: io::Error,
) -> Result<RecoveryParentSync, RecoveryCommitFailure> {
    let RecoveryStagedPaths {
        stage,
        destination,
        backup,
    } = paths;
    let destination_ratification =
        open_windows_recovery_artifact_for_ratification(access, destination).map_err(|error| {
            uncertain_windows_recovery_failure(
                stage,
                backup,
                &error,
                "the destination could not be inspected after replacement failure",
            )
        })?;
    let destination_state = destination_ratification
        .as_ref()
        .map(|artifact| artifact.observation);
    let stage_artifact =
        open_windows_recovery_artifact_for_cleanup(access, stage).map_err(|error| {
            uncertain_windows_recovery_failure(
                stage,
                backup,
                &error,
                "the staged recovery snapshot could not be verified after replacement failure",
            )
        })?;
    let backup_artifact =
        open_windows_recovery_artifact_for_cleanup(access, backup).map_err(|error| {
            uncertain_windows_recovery_failure(
                stage,
                backup,
                &error,
                "the predecessor recovery backup could not be verified after replacement failure",
            )
        })?;
    let stage_state = stage_artifact.as_ref().map(|artifact| artifact.observation);
    let backup_state = backup_artifact
        .as_ref()
        .map(|artifact| artifact.observation);
    if destination_state.is_some_and(|actual| intended.matches(actual)) {
        drop((stage_artifact, backup_artifact));
        return finalize_reconciled_windows_recovery(
            access,
            paths,
            intended,
            expected,
            &platform_error,
            false,
        )
        .map(|()| RecoveryParentSync::UnsupportedAfterReconciliation);
    }

    let stage_is_intended = stage_state.is_some_and(|actual| intended.matches(actual));
    if destination_state == Some(expected) && stage_is_intended && backup_state.is_none() {
        let artifact = stage_artifact.expect("the verified intended stage must be open");
        delete_verified_windows_recovery_artifact(artifact).map_err(|error| {
            uncertain_windows_recovery_failure(
                stage,
                backup,
                &error,
                "the proven non-committing recovery stage could not be cleaned safely",
            )
        })?;
        return Err(RecoveryCommitFailure::preserve_windows_artifacts(
            platform_error,
        ));
    }

    if destination_state.is_none() && stage_is_intended && backup_state == Some(expected) {
        drop(backup_artifact);
        let artifact = stage_artifact.expect("the verified intended stage must be open");
        return complete_missing_windows_recovery_destination(
            access,
            paths,
            artifact,
            intended,
            expected,
            &platform_error,
        );
    }

    Err(uncertain_windows_recovery_failure(
        stage,
        backup,
        &platform_error,
        "the replacement failure left an unexplained path state",
    ))
}

#[cfg(all(windows, test))]
fn complete_missing_windows_recovery_destination(
    access: WindowsRecoveryArtifactAccess<'_>,
    paths: RecoveryStagedPaths<'_>,
    artifact: OpenRecoveryArtifact,
    intended: IntendedWindowsRecoveryContent,
    expected: RecoveryArtifactObservation,
    platform_error: &io::Error,
) -> Result<RecoveryParentSync, RecoveryCommitFailure> {
    let completion =
        access.install_new_from_verified_stage(paths.stage, paths.destination, &artifact);
    drop(artifact);
    match completion {
        Ok(receipt) => {
            let (_outcome, parent_sync) = receipt.into_parts();
            finalize_reconciled_windows_recovery(
                access,
                paths,
                intended,
                expected,
                platform_error,
                false,
            )
            .map(|()| RecoveryParentSync::bound(parent_sync))
        }
        Err(completion_error) => finalize_reconciled_windows_recovery(
            access,
            paths,
            intended,
            expected,
            &completion_error,
            false,
        )
        .map(|()| RecoveryParentSync::UnsupportedAfterReconciliation),
    }
}

#[cfg(all(windows, test))]
fn finalize_reconciled_windows_recovery(
    access: WindowsRecoveryArtifactAccess<'_>,
    paths: RecoveryStagedPaths<'_>,
    intended: IntendedWindowsRecoveryContent,
    expected: RecoveryArtifactObservation,
    cause: &io::Error,
    backup_required: bool,
) -> Result<(), RecoveryCommitFailure> {
    finalize_reconciled_windows_recovery_with_cleanup_hook(
        access,
        paths,
        intended,
        expected,
        cause,
        backup_required,
        || Ok(()),
    )
}

#[cfg(all(windows, test))]
fn finalize_reconciled_windows_recovery_with_cleanup_hook(
    access: WindowsRecoveryArtifactAccess<'_>,
    paths: RecoveryStagedPaths<'_>,
    intended: IntendedWindowsRecoveryContent,
    expected: RecoveryArtifactObservation,
    cause: &io::Error,
    backup_required: bool,
    before_cleanup: impl FnOnce() -> io::Result<()>,
) -> Result<(), RecoveryCommitFailure> {
    let RecoveryStagedPaths {
        stage,
        destination,
        backup,
    } = paths;
    let destination_ratification =
        open_windows_recovery_artifact_for_ratification(access, destination).map_err(|error| {
            uncertain_windows_recovery_failure(
                stage,
                backup,
                &error,
                "the recovery destination could not be verified after reconciliation",
            )
        })?;
    let destination_state = destination_ratification
        .as_ref()
        .map(|artifact| artifact.observation);
    let stage_artifact =
        open_windows_recovery_artifact_for_cleanup(access, stage).map_err(|error| {
            uncertain_windows_recovery_failure(
                stage,
                backup,
                &error,
                "the recovery stage could not be verified after reconciliation",
            )
        })?;
    let backup_artifact =
        open_windows_recovery_artifact_for_cleanup(access, backup).map_err(|error| {
            uncertain_windows_recovery_failure(
                stage,
                backup,
                &error,
                "the recovery backup could not be verified after reconciliation",
            )
        })?;
    let stage_state = stage_artifact.as_ref().map(|artifact| artifact.observation);
    let backup_state = backup_artifact
        .as_ref()
        .map(|artifact| artifact.observation);
    let destination_matches = destination_state.is_some_and(|actual| intended.matches(actual));
    let stage_matches_or_is_absent = stage_state.is_none_or(|actual| intended.matches(actual));
    let backup_matches_or_is_absent = if backup_required {
        backup_state == Some(expected)
    } else {
        backup_state.is_none_or(|actual| actual == expected)
    };
    if !reconciled_cleanup_state_is_exact(
        destination_matches,
        stage_matches_or_is_absent,
        backup_matches_or_is_absent,
    ) {
        return Err(uncertain_windows_recovery_failure(
            stage,
            backup,
            cause,
            "the replacement result could not be reconciled exactly",
        ));
    }
    before_cleanup().map_err(|error| {
        uncertain_windows_recovery_failure(
            stage,
            backup,
            &error,
            "recovery cleanup could not proceed after exact verification",
        )
    })?;
    if let Some(artifact) = stage_artifact {
        delete_verified_windows_recovery_artifact(artifact).map_err(|error| {
            uncertain_windows_recovery_failure(
                stage,
                backup,
                &error,
                "the duplicate recovery stage could not be cleaned safely",
            )
        })?;
    }
    if let Some(artifact) = backup_artifact {
        delete_verified_windows_recovery_artifact(artifact).map_err(|error| {
            uncertain_windows_recovery_failure(
                stage,
                backup,
                &error,
                "the predecessor recovery backup could not be cleaned safely",
            )
        })?;
    }
    drop(destination_ratification);
    Ok(())
}

#[cfg(all(windows, test))]
fn uncertain_windows_recovery_failure(
    stage: &Path,
    backup: &Path,
    cause: &io::Error,
    detail: &str,
) -> RecoveryCommitFailure {
    let stage = windows_recovery_artifact_label(stage, "a private recovery stage");
    let backup = windows_recovery_artifact_label(backup, "a private recovery backup");
    let os_code = cause
        .raw_os_error()
        .map_or_else(String::new, |code| format!(", OS code {code}"));
    RecoveryCommitFailure::preserve_windows_artifacts(io::Error::new(
        cause.kind(),
        format!(
            "{detail} after {:?}{os_code}. Recovery candidates {stage} and {backup} were preserved when present. Inspect the canonical recovery record and every existing candidate before retrying or removing either candidate.",
            cause.kind()
        ),
    ))
}

#[cfg(all(windows, test))]
fn windows_recovery_artifact_label(path: &Path, fallback: &str) -> String {
    path.file_name().map_or_else(
        || fallback.to_owned(),
        |name| format!("`{}`", name.to_string_lossy()),
    )
}

#[cfg(any(windows, test))]
fn exclusive_stage_path(
    parent: &Path,
    instance_id: RecoveryInstanceId,
    kind: TemporaryArtifactKind,
) -> io::Result<PathBuf> {
    let path = parent.join(format!(
        ".noter-recovery-{}-00000000000000000000000000000000.{}",
        hex16(&instance_id.as_bytes()),
        kind.extension()
    ));
    match fs::symlink_metadata(&path) {
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::ResourceBusy,
            format!(
                "a retained recovery {} requires startup review before persistence can retry",
                kind.extension()
            ),
        )),
        Err(error) => classify_available_recovery_slot(path, error),
    }
}

#[cfg(any(windows, test))]
fn classify_available_recovery_slot(path: PathBuf, error: io::Error) -> io::Result<PathBuf> {
    if error.kind() == io::ErrorKind::NotFound {
        Ok(path)
    } else {
        Err(error)
    }
}

fn keyed_temporary_instance(path: &Path) -> Option<RecoveryInstanceId> {
    let name = path.file_name()?.to_str()?;
    let remainder = name.strip_prefix(".noter-recovery-")?;
    let (instance_hex, random_and_extension) = remainder.split_once('-')?;
    let (random_hex, extension) = random_and_extension.rsplit_once('.')?;
    if !matches!(extension, "stage" | "backup") {
        return None;
    }
    let _ = decode_hex16(random_hex)?;
    decode_hex16(instance_hex).map(RecoveryInstanceId::new)
}

fn decode_hex16(value: &str) -> Option<[u8; 16]> {
    if value.len() != 32 {
        return None;
    }
    let mut bytes = [0_u8; 16];
    for (index, byte) in bytes.iter_mut().enumerate() {
        let offset = index.saturating_mul(2);
        *byte = u8::from_str_radix(value.get(offset..offset.saturating_add(2))?, 16).ok()?;
    }
    Some(bytes)
}

fn hex16(bytes: &[u8; 16]) -> String {
    let mut out = String::with_capacity(32);
    for byte in bytes {
        use std::fmt::Write as _;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::edit::Selection;
    use crate::core::recovery::{
        RECOVERY_MAGIC, RECOVERY_SCHEMA_VERSION, RecoveryDocumentId, RecoveryLineageGeneration,
        RecoverySnapshotParts, RecoveryWallTime,
    };
    use crate::core::revision::Revision;
    use crate::core::save::ContentFingerprint;
    use crate::core::text_format::{Bom, Encoding};
    use tempfile::tempdir;

    fn sample_snapshot(instance: u8, content: &[u8]) -> RecoverySnapshot {
        snapshot_with_document(instance, instance, u64::from(instance), 2, content)
    }

    fn indexed_instance(index: usize) -> RecoveryInstanceId {
        let mut bytes = [0_u8; 16];
        bytes[..std::mem::size_of::<usize>()].copy_from_slice(&index.to_le_bytes());
        RecoveryInstanceId::new(bytes)
    }

    fn snapshot_at(
        instance: u8,
        revision: u64,
        updated_at: u64,
        content: &[u8],
    ) -> RecoverySnapshot {
        snapshot_with_document(9, instance, revision, updated_at, content)
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn identity_probe_owner() -> io::Result<()> {
        let Some(root) = std::env::var_os("NOTER_TEST_RECOVERY_IDENTITY_ROOT") else {
            return Ok(());
        };
        let root = PathBuf::from(root);
        let state = root.join("state");
        let store = RecoveryStore::open_in_state(&state)?;
        let predecessor = snapshot_at(80, 1, 1, b"previous private recovery");
        let replacement = snapshot_at(80, 2, 2, b"latest private recovery");
        let unrelated = snapshot_at(81, 7, 7, b"unrelated private recovery");
        store.persist(&predecessor)?;
        store.persist(&unrelated)?;
        let lease = store.try_hold_live_lease(replacement.instance_id())?;
        let result = write_atomic_private_unix_with(
            &store,
            &store.record_path(replacement.instance_id()),
            replacement.instance_id(),
            &replacement.encode(),
            |_| {
                fs::write(root.join("ready"), b"private stage and live lease held")?;
                let deadline = std::time::Instant::now() + std::time::Duration::from_mins(1);
                while !root.join("release").exists() {
                    if std::time::Instant::now() >= deadline {
                        return Err(io::Error::new(
                            io::ErrorKind::TimedOut,
                            "identity probe timeout",
                        ));
                    }
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                // Retain the exact staged successor for normal startup review.
                Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    "identity probe completed",
                ))
            },
            || unreachable!("identity probe stops before rename"),
        );
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::Interrupted);
        drop(lease);
        drop(store);
        let store = RecoveryStore::open_in_state(&state)?;
        let scan = store.scan_startup()?;
        assert!(!scan.has_omissions());
        assert_eq!(scan.entries().len(), 2);
        let recovered = scan
            .entries()
            .iter()
            .map(offer)
            .find(|entry| entry.metadata().instance_id() == replacement.instance_id())
            .expect("staged successor must be offered");
        assert_eq!(recovered.metadata().revision(), replacement.revision());
        assert_eq!(recovered.superseded().len(), 1);
        assert_eq!(
            store.load_record(recovered.primary())?.content(),
            replacement.content()
        );
        assert_eq!(
            store.load_record(&recovered.superseded()[0])?.content(),
            predecessor.content()
        );
        let other = scan
            .entries()
            .iter()
            .map(offer)
            .find(|entry| entry.metadata().instance_id() == unrelated.instance_id())
            .expect("unrelated recovery must remain available");
        assert_eq!(
            store.load_record(other.primary())?.content(),
            unrelated.content()
        );
        fs::write(
            root.join("complete"),
            b"exact private restart candidates retained",
        )?;
        Ok(())
    }

    #[cfg(any(unix, windows))]
    mod process_interruption {
        use super::*;
        use std::process::{Child, Command, Stdio};
        use std::time::{Duration, Instant};

        const ROOT_ENV: &str = "NOTER_TEST_RECOVERY_INTERRUPTION_ROOT";
        const CASE_ENV: &str = "NOTER_TEST_RECOVERY_INTERRUPTION_CASE";
        const CHILD_TEST: &str =
            "core::recovery_store::tests::process_interruption::interruption_child";
        const READY: &[u8] = b"recovery boundary reached";
        #[cfg(windows)]
        const CASES: &[(&str, WindowsRecoveryBarrier, bool, bool)] = &[
            ("backup-before", WindowsRecoveryBarrier::Backup, false, true),
            ("backup-after", WindowsRecoveryBarrier::Backup, true, true),
            ("stage-before", WindowsRecoveryBarrier::Stage, false, true),
            ("stage-after", WindowsRecoveryBarrier::Stage, true, true),
            (
                "cleanup-before",
                WindowsRecoveryBarrier::Cleanup,
                false,
                true,
            ),
            ("cleanup-after", WindowsRecoveryBarrier::Cleanup, true, true),
            ("first-before", WindowsRecoveryBarrier::Stage, false, false),
            ("first-after", WindowsRecoveryBarrier::Stage, true, false),
        ];

        struct KillOnDrop(Child);

        impl Drop for KillOnDrop {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }

        // The child invokes the real replacement protocol with its directories,
        // artifact handles, and live lease held. Only its existing barrier seam
        // pauses execution; no production environment switch is introduced.
        #[test]
        fn interruption_child() -> io::Result<()> {
            let Some(root) = std::env::var_os(ROOT_ENV) else {
                return Ok(());
            };
            let case = std::env::var(CASE_ENV).expect("interruption case");
            #[cfg(windows)]
            let &(_, boundary, after_sync, _) = CASES
                .iter()
                .find(|(name, ..)| *name == case)
                .expect("known interruption case");
            let root = PathBuf::from(root);
            let store = RecoveryStore::open(root.join("state"))?;
            let replacement = snapshot_at(80, 2, 2, b"latest recovery");
            let _lease = store.try_hold_live_lease(replacement.instance_id())?;
            #[cfg(unix)]
            {
                let pause = |point: &str| {
                    if case == point {
                        pause_at_boundary(&root)?;
                    }
                    Ok::<(), io::Error>(())
                };
                write_atomic_private_unix_with(
                    &store,
                    &store.record_path(replacement.instance_id()),
                    replacement.instance_id(),
                    &replacement.encode(),
                    |_| pause("before-rename"),
                    || pause("before-sync"),
                )?;
                pause("after-sync")?;
            }
            #[cfg(windows)]
            write_atomic_private_windows_bound_with(
                &store,
                &store.record_path(replacement.instance_id()),
                replacement.instance_id(),
                &replacement.encode(),
                |point, directory| {
                    if point == boundary && !after_sync {
                        pause_at_boundary(&root)?;
                    }
                    directory.sync()?;
                    if point == boundary && after_sync {
                        pause_at_boundary(&root)?;
                    }
                    Ok(())
                },
            )?;
            panic!("interruption child completed without reaching its boundary");
        }

        fn pause_at_boundary(root: &Path) -> io::Result<()> {
            fs::write(root.join("ready"), READY)?;
            // A lost parent cannot leave an indefinitely parked child behind.
            let deadline = Instant::now() + Duration::from_mins(1);
            while Instant::now() < deadline {
                std::thread::park_timeout(Duration::from_secs(1));
            }
            Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "interruption parent did not terminate the child",
            ))
        }

        fn interrupt_at_boundary(
            root: &Path,
            case: &str,
            while_paused: impl FnOnce() -> io::Result<()>,
        ) -> io::Result<()> {
            let mut child = KillOnDrop(
                Command::new(std::env::current_exe()?)
                    .args(["--exact", CHILD_TEST, "--nocapture", "--test-threads=1"])
                    .env(ROOT_ENV, root)
                    .env(CASE_ENV, case)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::inherit())
                    .spawn()?,
            );
            let deadline = Instant::now() + Duration::from_secs(30);
            loop {
                if let Some(status) = child.0.try_wait()? {
                    return Err(io::Error::other(format!(
                        "interruption child exited before {case}: {status}"
                    )));
                }
                match fs::read(root.join("ready")) {
                    Ok(bytes) if bytes == READY => break,
                    Ok(_) => {}
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                    Err(error) => return Err(error),
                }
                if Instant::now() >= deadline {
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        format!("interruption child did not reach {case}"),
                    ));
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            while_paused()?;
            child.0.kill()?;
            assert!(!child.0.wait()?.success(), "child must be forcibly stopped");
            Ok(())
        }

        #[cfg(unix)]
        #[test]
        fn terminated_unix_writer_retains_exact_restart_candidates() -> io::Result<()> {
            for case in ["before-rename", "before-sync", "after-sync"] {
                for existing in [false, true] {
                    let dir = tempdir()?;
                    let state_root = dir.path().join("state");
                    let store = RecoveryStore::open(&state_root)?;
                    let previous = snapshot_at(80, 1, 1, b"previous recovery");
                    let latest = snapshot_at(80, 2, 2, b"latest recovery");
                    let other = snapshot_at(81, 7, 7, b"unrelated recovery");
                    store.persist(&other)?;
                    if existing {
                        store.persist(&previous)?;
                    }
                    let id = latest.instance_id();
                    let record = store.record_path(id);
                    let stage = unix_recovery_stage_path(&store.records_dir(), id);
                    interrupt_at_boundary(dir.path(), case, || {
                        assert!(store.instance_is_live(id)?, "{case}");
                        let visible = store.scan_startup()?;
                        assert!(!visible.has_omissions(), "{case}");
                        assert_eq!(visible.entries().len(), 1, "{case}");
                        assert_eq!(
                            offer(&visible.entries()[0]).metadata().instance_id(),
                            other.instance_id()
                        );
                        Ok(())
                    })?;
                    drop(store);

                    let store = RecoveryStore::open(&state_root)?;
                    assert!(!store.instance_is_live(id)?, "{case}");
                    let staged = case == "before-rename";
                    let check_files = || -> io::Result<()> {
                        assert_eq!(
                            fs::read(store.record_path(other.instance_id()))?,
                            other.encode()
                        );
                        if staged {
                            assert_eq!(fs::read(&stage)?, latest.encode());
                            if existing {
                                assert_eq!(fs::read(&record)?, previous.encode());
                            } else {
                                assert!(!record.try_exists()?);
                            }
                        } else {
                            assert!(!stage.try_exists()?);
                            assert_eq!(fs::read(&record)?, latest.encode());
                        }
                        Ok(())
                    };
                    check_files()?;
                    let scan = store.scan_startup()?;
                    assert!(!scan.has_omissions(), "{case}");
                    assert_eq!(scan.entries().len(), 2, "{case}");
                    let recovered = scan
                        .entries()
                        .iter()
                        .map(offer)
                        .find(|item| item.metadata().instance_id() == id)
                        .expect("interrupted writer must be recoverable");
                    assert_eq!(recovered.metadata().revision(), latest.revision());
                    assert_eq!(
                        store.load_record(recovered.primary())?.content(),
                        latest.content()
                    );
                    assert_eq!(
                        recovered.superseded().len(),
                        usize::from(staged && existing)
                    );
                    if staged && existing {
                        assert_eq!(
                            store.load_record(&recovered.superseded()[0])?.content(),
                            previous.content()
                        );
                    }
                    check_files()?;
                }
            }
            Ok(())
        }

        #[cfg(windows)]
        #[test]
        fn terminated_windows_writer_retains_exact_restart_candidates() -> io::Result<()> {
            for &(case, boundary, _, has_predecessor) in CASES {
                let dir = tempdir()?;
                let state_root = dir.path().join("state");
                fs::create_dir(&state_root)?;
                let store = RecoveryStore::open(&state_root)?;
                let predecessor = snapshot_at(80, 1, 1, b"previous recovery");
                let replacement = snapshot_at(80, 2, 2, b"latest recovery");
                let unrelated = snapshot_at(81, 7, 7, b"unrelated recovery");
                store.persist(&unrelated)?;
                if has_predecessor {
                    store.persist(&predecessor)?;
                }
                let canonical = store.record_path(replacement.instance_id());
                let unrelated_path = store.record_path(unrelated.instance_id());
                let stage = exclusive_stage_path(
                    &store.records_dir(),
                    replacement.instance_id(),
                    TemporaryArtifactKind::Stage,
                )?;
                let backup = exclusive_stage_path(
                    &store.records_dir(),
                    replacement.instance_id(),
                    TemporaryArtifactKind::Backup,
                )?;
                let outside = dir.path().join("outside.txt");
                fs::write(&outside, b"unrelated original file")?;
                drop(store);

                interrupt_at_boundary(dir.path(), case, || Ok(()))?;

                let store = RecoveryStore::open(&state_root)?;
                let retains_predecessor =
                    has_predecessor && boundary != WindowsRecoveryBarrier::Cleanup;
                let installed = boundary != WindowsRecoveryBarrier::Backup;
                assert_eq!(canonical.exists(), installed, "{case}");
                assert_eq!(stage.exists(), !installed, "{case}");
                assert_eq!(backup.exists(), retains_predecessor, "{case}");
                let latest_path = if installed { &canonical } else { &stage };
                assert_eq!(fs::read(latest_path)?, replacement.encode(), "{case}");
                if retains_predecessor {
                    assert_eq!(fs::read(&backup)?, predecessor.encode(), "{case}");
                }
                // Two stale lease proofs plus the exact expected snapshots.
                assert_eq!(
                    fs::read_dir(store.records_dir())?
                        .collect::<io::Result<Vec<_>>>()?
                        .len(),
                    4 + usize::from(retains_predecessor),
                    "{case}"
                );
                let scan = store.scan_startup()?;
                assert!(!scan.has_omissions(), "{case}");
                assert_eq!(scan.entries().len(), 2, "{case}");
                let recovered = scan
                    .entries()
                    .iter()
                    .map(offer)
                    .find(|offer| offer.metadata().instance_id() == replacement.instance_id())
                    .expect("latest recovery must be offered after process termination");
                assert_eq!(
                    recovered.metadata().revision(),
                    replacement.revision(),
                    "{case}"
                );
                assert_eq!(
                    recovered.superseded().len(),
                    usize::from(retains_predecessor),
                    "{case}"
                );
                assert_eq!(
                    store.load_record(recovered.primary())?.content(),
                    replacement.content(),
                    "{case}"
                );
                if retains_predecessor {
                    assert_eq!(
                        store.load_record(&recovered.superseded()[0])?.content(),
                        predecessor.content(),
                        "{case}"
                    );
                }
                assert_eq!(fs::read(latest_path)?, replacement.encode(), "{case}");
                if retains_predecessor {
                    assert_eq!(fs::read(&backup)?, predecessor.encode(), "{case}");
                }
                assert_eq!(fs::read(unrelated_path)?, unrelated.encode(), "{case}");
                assert_eq!(fs::read(&outside)?, b"unrelated original file", "{case}");
                eprintln!(
                    "Windows recovery interruption {case}: exact restart candidates and unrelated bytes preserved"
                );
            }
            Ok(())
        }
    }

    fn snapshot_with_document(
        document: u8,
        instance: u8,
        revision: u64,
        updated_at: u64,
        content: &[u8],
    ) -> RecoverySnapshot {
        RecoverySnapshot::try_new(RecoverySnapshotParts {
            document_id: RecoveryDocumentId::new([document; 16]),
            instance_id: RecoveryInstanceId::new([instance; 16]),
            revision: Revision::new(revision),
            created_at: RecoveryWallTime::from_unix_millis(1),
            updated_at: RecoveryWallTime::from_unix_millis(updated_at),
            original_path: b"memo.txt".to_vec(),
            bom: Bom::Absent,
            encoding: Encoding::Utf8,
            selection: Selection::caret(content.len().min(1)),
            content: content.to_vec(),
        })
        .expect("snapshot")
    }

    fn offer(entry: &RecoveryScanEntry) -> &RecoveryOffer {
        let RecoveryScanDisposition::Offer(offer) = entry.disposition() else {
            panic!("expected recovery offer, got {:?}", entry.disposition());
        };
        offer
    }

    #[cfg(windows)]
    #[test]
    fn state_bound_store_clones_and_peers_retain_the_namespace() -> io::Result<()> {
        let parent = tempdir()?;
        let state = parent.path().join("state");
        let moved = parent.path().join("moved-state");
        let first = RecoveryStore::open_in_state(&state)?;
        let cloned = first.clone();
        let peer = RecoveryStore::open_in_state(&state)?;

        assert!(fs::rename(&state, &moved).is_err());
        drop(peer);
        drop(first);
        assert!(
            fs::rename(&state, &moved).is_err(),
            "the final clone must retain every namespace handle"
        );

        drop(cloned);
        fs::rename(&state, &moved)?;
        assert!(!state.exists());
        assert!(moved.is_dir());
        Ok(())
    }

    fn load_offer(
        store: &RecoveryStore,
        entry: &RecoveryScanEntry,
    ) -> io::Result<ValidatedRecoveryRecord> {
        store.load_record(offer(entry).primary())
    }

    fn encode_v1(snapshot: &RecoverySnapshot) -> Vec<u8> {
        const V1_HEADER_LEN: usize = 130;
        let path_len = u32::try_from(snapshot.original_path().len()).expect("fixture path length");
        let content_len = u64::try_from(snapshot.content().len()).expect("fixture content length");
        let checksum = ContentFingerprint::from_bytes(snapshot.content());
        let mut bytes = Vec::with_capacity(
            V1_HEADER_LEN + snapshot.original_path().len() + snapshot.content().len(),
        );
        bytes.extend_from_slice(RECOVERY_MAGIC);
        bytes.extend_from_slice(&1_u32.to_le_bytes());
        bytes.extend_from_slice(&snapshot.document_id().as_bytes());
        bytes.extend_from_slice(&snapshot.instance_id().as_bytes());
        bytes.extend_from_slice(&snapshot.revision().get().to_le_bytes());
        bytes.extend_from_slice(&snapshot.created_at().unix_millis().to_le_bytes());
        bytes.extend_from_slice(&snapshot.updated_at().unix_millis().to_le_bytes());
        bytes.extend_from_slice(&path_len.to_le_bytes());
        bytes.push(u8::from(snapshot.bom() == Bom::Utf8));
        bytes.push(0);
        bytes.extend_from_slice(
            &u64::try_from(snapshot.selection().anchor())
                .expect("fixture selection")
                .to_le_bytes(),
        );
        bytes.extend_from_slice(
            &u64::try_from(snapshot.selection().active())
                .expect("fixture selection")
                .to_le_bytes(),
        );
        bytes.extend_from_slice(&content_len.to_le_bytes());
        bytes.extend_from_slice(checksum.as_bytes());
        bytes.extend_from_slice(snapshot.original_path());
        bytes.extend_from_slice(snapshot.content());
        bytes
    }

    #[test]
    fn omission_flags_have_independent_exact_semantics() {
        let empty = RecoveryStartupScan::default();
        assert!(!empty.limit_reached());
        assert!(!empty.directory_limit_reached());
        assert!(!empty.byte_limit_reached());
        assert!(!empty.offers_omitted());
        assert!(!empty.superseded_handles_omitted());
        assert!(!empty.has_omissions());

        let cases = [
            (FILE_LIMIT_REACHED, [true, false, false, false, false]),
            (DIRECTORY_LIMIT_REACHED, [false, true, false, false, false]),
            (BYTE_LIMIT_REACHED, [false, false, true, false, false]),
            (OFFERS_OMITTED, [false, false, false, true, false]),
            (
                SUPERSEDED_HANDLES_OMITTED,
                [false, false, false, false, true],
            ),
        ];
        for (flag, expected) in cases {
            let mut scan = RecoveryStartupScan::default();
            scan.note_omission(flag);
            assert_eq!(
                [
                    scan.limit_reached(),
                    scan.directory_limit_reached(),
                    scan.byte_limit_reached(),
                    scan.offers_omitted(),
                    scan.superseded_handles_omitted(),
                ],
                expected
            );
            assert!(scan.has_omissions());
        }

        let quarantine_only = RecoveryStartupScan {
            quarantine_results_omitted: 1,
            ..RecoveryStartupScan::default()
        };
        assert!(quarantine_only.has_omissions());
    }

    #[test]
    fn recovery_directory_missing_classification_is_exact() {
        assert!(recovery_directory_error_is_missing(io::ErrorKind::NotFound));
        assert!(!recovery_directory_error_is_missing(
            io::ErrorKind::PermissionDenied
        ));
        assert!(!recovery_directory_error_is_missing(io::ErrorKind::Other));
    }

    #[test]
    fn recovery_store_decision_predicates_cover_each_independent_input() {
        assert!(valid_live_file_shape(true, 1));
        assert!(!valid_live_file_shape(false, 1));
        assert!(!valid_live_file_shape(true, 2));

        assert!(file_binding_matches(true, true));
        assert!(!file_binding_matches(false, true));
        assert!(!file_binding_matches(true, false));

        assert!(complete_bound_read_matches(true, true, true));
        assert!(!complete_bound_read_matches(false, true, true));
        assert!(!complete_bound_read_matches(true, false, true));
        assert!(!complete_bound_read_matches(true, true, false));

        assert!(stable_live_lease_binding_matches(true, true));
        assert!(!stable_live_lease_binding_matches(false, true));
        assert!(!stable_live_lease_binding_matches(true, false));

        assert!(reconciled_cleanup_state_is_exact(true, true, true));
        assert!(!reconciled_cleanup_state_is_exact(false, true, true));
        assert!(!reconciled_cleanup_state_is_exact(true, false, true));
        assert!(!reconciled_cleanup_state_is_exact(true, true, false));

        assert!(!exceeds_recovery_file_bound(MAX_RECOVERY_FILE_BYTES));
        assert!(exceeds_recovery_file_bound(MAX_RECOVERY_FILE_BYTES + 1));

        let original = classify_nonbusy_lease_error(
            io::Error::new(io::ErrorKind::PermissionDenied, "original lease error"),
            false,
        );
        assert_eq!(original.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(original.to_string(), "original lease error");
        let reclassified = classify_nonbusy_lease_error(
            io::Error::new(io::ErrorKind::PermissionDenied, "original lease error"),
            true,
        );
        assert_eq!(reclassified.kind(), io::ErrorKind::ResourceBusy);
        assert_eq!(
            reclassified.to_string(),
            "recovery live lease is held by another Noter window"
        );

        let busy = classify_live_lease_acquisition_error(
            io::Error::new(io::ErrorKind::ResourceBusy, "exact contention evidence"),
            || panic!("an exact contention result must not be probed again"),
        );
        assert_eq!(busy.kind(), io::ErrorKind::ResourceBusy);
        assert_eq!(busy.to_string(), "exact contention evidence");

        let mut probed = false;
        let inferred_busy = classify_live_lease_acquisition_error(
            io::Error::new(io::ErrorKind::PermissionDenied, "ambiguous lease failure"),
            || {
                probed = true;
                true
            },
        );
        assert!(probed);
        assert_eq!(inferred_busy.kind(), io::ErrorKind::ResourceBusy);

        assert!(is_quarantine_name_collision(io::ErrorKind::AlreadyExists));
        assert!(!is_quarantine_name_collision(
            io::ErrorKind::PermissionDenied
        ));
        assert!(!is_quarantine_name_collision(io::ErrorKind::NotADirectory));

        assert!(requires_path_delete_fallback(io::ErrorKind::Unsupported));
        assert!(!requires_path_delete_fallback(
            io::ErrorKind::PermissionDenied
        ));
        assert!(!requires_path_delete_fallback(io::ErrorKind::ResourceBusy));

        let available = PathBuf::from("available-recovery-slot.stage");
        assert_eq!(
            classify_available_recovery_slot(
                available.clone(),
                io::Error::new(io::ErrorKind::NotFound, "injected absent slot"),
            )
            .expect("only an absent slot is available"),
            available
        );
        let code = if cfg!(windows) { 5 } else { 13 };
        let inaccessible = classify_available_recovery_slot(
            PathBuf::from("inaccessible-recovery-slot.stage"),
            io::Error::from_raw_os_error(code),
        )
        .expect_err("an inaccessible slot must not be treated as absent");
        assert_eq!(inaccessible.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(inaccessible.raw_os_error(), Some(code));
    }

    #[test]
    fn live_lease_fact_comparison_requires_real_identity_and_link_count() -> io::Result<()> {
        let directory = tempdir()?;
        let first_path = directory.path().join("first.live");
        let alias_path = directory.path().join("first-alias.live");
        let second_path = directory.path().join("second.live");
        fs::write(&first_path, b"first lease")?;
        fs::write(&second_path, b"second lease")?;

        let initial = noter_platform::file_facts(&File::open(&first_path)?)?;
        let same = noter_platform::file_facts(&File::open(&first_path)?)?;
        let different = noter_platform::file_facts(&File::open(&second_path)?)?;
        assert!(live_lease_facts_match(same, initial));
        assert!(!live_lease_facts_match(different, initial));

        fs::hard_link(&first_path, &alias_path)?;
        let linked = noter_platform::file_facts(&File::open(&first_path)?)?;
        let alias = noter_platform::file_facts(&File::open(&alias_path)?)?;
        assert_eq!(linked.identity(), initial.identity());
        assert_ne!(linked.link_count(), initial.link_count());
        assert!(!live_lease_facts_match(linked, initial));
        assert!(live_lease_facts_match(linked, alias));
        Ok(())
    }

    #[test]
    fn recovery_instance_sources_reconcile_only_when_they_agree() {
        let first = RecoveryInstanceId::new([1; 16]);
        let second = RecoveryInstanceId::new([2; 16]);
        assert_eq!(
            reconcile_recovery_instance_ids(Some(first), Some(first)),
            Ok(Some(first))
        );
        assert_eq!(
            reconcile_recovery_instance_ids(Some(first), None),
            Ok(Some(first))
        );
        assert_eq!(
            reconcile_recovery_instance_ids(None, Some(first)),
            Ok(Some(first))
        );
        assert_eq!(reconcile_recovery_instance_ids(None, None), Ok(None));
        assert_eq!(
            reconcile_recovery_instance_ids(Some(first), Some(second)),
            Err(())
        );
    }

    #[test]
    fn recovery_artifact_names_and_minimal_headers_are_exact() -> io::Result<()> {
        let dir = tempdir()?;
        let store = RecoveryStore::open(dir.path())?;
        let snapshot = sample_snapshot(22, b"header");
        let instance_id = snapshot.instance_id();
        assert_eq!(
            recovery_artifact_instance(&store.record_path(instance_id)),
            Some(instance_id)
        );
        let stage = exclusive_stage_path(
            &store.records_dir(),
            instance_id,
            TemporaryArtifactKind::Stage,
        )?;
        let backup = exclusive_stage_path(
            &store.records_dir(),
            instance_id,
            TemporaryArtifactKind::Backup,
        )?;
        assert_eq!(recovery_artifact_instance(&stage), Some(instance_id));
        assert_eq!(recovery_artifact_instance(&backup), Some(instance_id));
        assert_eq!(
            recovery_artifact_instance(&store.records_dir().join("not-a-record.txt")),
            None
        );

        let path = store.records_dir().join("minimal-header.bin");
        let mut header = snapshot.encode();
        header.truncate(44);
        fs::write(&path, &header)?;
        let file = File::open(&path)?;
        assert_eq!(peek_recovery_instance(&file, 43)?, None);
        assert_eq!(peek_recovery_instance(&file, 44)?, Some(instance_id));

        let mut legacy = header.clone();
        legacy[8..12].copy_from_slice(&1_u32.to_le_bytes());
        fs::write(&path, &legacy)?;
        let file = File::open(&path)?;
        assert_eq!(peek_recovery_instance(&file, 44)?, Some(instance_id));

        let mut bad_magic = header.clone();
        bad_magic[0] ^= 1;
        fs::write(&path, bad_magic)?;
        let file = File::open(&path)?;
        assert_eq!(peek_recovery_instance(&file, 44)?, None);

        let mut unknown_schema = header;
        unknown_schema[8..12].copy_from_slice(&99_u32.to_le_bytes());
        fs::write(&path, unknown_schema)?;
        let file = File::open(&path)?;
        assert_eq!(peek_recovery_instance(&file, 44)?, None);
        Ok(())
    }

    #[test]
    fn quarantine_copy_verification_rejects_mismatch_and_trailing_bytes() -> io::Result<()> {
        let dir = tempdir()?;
        let path = dir.path().join("quarantine-copy.bin");
        fs::write(&path, b"exact bytes")?;

        let mut file = File::open(&path)?;
        verify_exact_bytes(&mut file, b"exact bytes")?;

        let mut file = File::open(&path)?;
        let mismatch = verify_exact_bytes(&mut file, b"exact bytez")
            .expect_err("a byte mismatch must fail verification");
        assert_eq!(mismatch.kind(), io::ErrorKind::InvalidData);

        let mut file = File::open(&path)?;
        let trailing = verify_exact_bytes(&mut file, b"exact")
            .expect_err("trailing bytes must fail verification");
        assert_eq!(trailing.kind(), io::ErrorKind::InvalidData);
        Ok(())
    }

    #[test]
    fn persist_scan_and_delete_round_trip() -> io::Result<()> {
        let dir = tempdir()?;
        let store = RecoveryStore::open(dir.path())?;
        let snapshot = sample_snapshot(1, b"recovered text");
        store.persist(&snapshot)?;

        let entries = store.scan_startup()?;
        assert_eq!(entries.len(), 1);
        assert!(!offer(&entries[0]).superseded_omitted());
        let record = load_offer(&store, &entries[0])?;
        assert_eq!(record.content(), b"recovered text");
        assert_eq!(record.instance_id(), snapshot.instance_id());
        assert_eq!(record.original_path(), b"memo.txt");
        assert!(entries[0].remains_in_records());
        assert!(entries[0].quarantine_error().is_none());

        // No stage or backup siblings should remain after a clean persist.
        let leftovers: Vec<_> = fs::read_dir(store.records_dir())?
            .filter_map(Result::ok)
            .map(|entry| entry.file_name())
            .filter(|name| {
                name.to_string_lossy().starts_with(".noter-recovery-")
                    || name.to_string_lossy().ends_with(".tmp")
            })
            .collect();
        assert!(
            leftovers.is_empty(),
            "unexpected recovery stage leftovers: {leftovers:?}"
        );

        store.persist(&sample_snapshot(1, b"updated"))?;
        let entries = store.scan_startup()?;
        assert_eq!(
            entries.len(),
            1,
            "unexpected recovery entries: {entries:#?}"
        );
        assert_eq!(load_offer(&store, &entries[0])?.content(), b"updated");

        store.delete_owned_artifacts(snapshot.instance_id())?;
        assert!(
            store
                .scan_startup()?
                .iter()
                .all(|entry| !matches!(entry.disposition(), RecoveryScanDisposition::Offer(_)))
        );
        store.delete_owned_artifacts(snapshot.instance_id())?;
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn atomic_recovery_install_syncs_bound_parent_after_path_rebind() -> io::Result<()> {
        let directory = tempdir()?;
        let active = directory.path().join("active");
        let moved = directory.path().join("moved");
        fs::create_dir(&active)?;
        let destination = active.join("record.bin");
        let snapshot = snapshot_at(60, 1, 10, b"bound recovery bytes");
        let bytes = snapshot.encode();
        let sync_called = std::cell::Cell::new(false);

        write_atomic_private_with_sync(
            &destination,
            snapshot.instance_id(),
            &bytes,
            |_stage, _destination, _backup| {
                panic!("an absent recovery destination must use exclusive installation")
            },
            |parent_sync| {
                sync_called.set(true);
                fs::rename(&active, &moved)?;
                fs::create_dir(&active)?;
                parent_sync.sync()
            },
        )?;

        assert!(sync_called.get());
        assert_eq!(fs::read(moved.join("record.bin"))?, bytes);
        assert!(!active.join("record.bin").exists());
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn unix_recovery_commit_consumes_the_reserved_stage() -> io::Result<()> {
        let directory = tempdir()?;
        let store = RecoveryStore::open(directory.path())?;
        let destination = store.records_dir().join("record.bin");
        let first = snapshot_at(60, 6, 15, b"first recovery");
        let second = snapshot_at(60, 7, 16, b"second recovery");
        let stage = unix_recovery_stage_path(&store.records_dir(), first.instance_id());

        write_atomic_private_unix(&store, &destination, first.instance_id(), &first.encode())?;
        assert_eq!(fs::read(&destination)?, first.encode());
        assert!(!stage.exists());

        write_atomic_private_unix(&store, &destination, second.instance_id(), &second.encode())?;
        assert_eq!(fs::read(&destination)?, second.encode());
        assert!(!stage.exists());
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn unix_recovery_commit_stays_in_original_parent_during_rebind() -> io::Result<()> {
        let directory = tempdir()?;
        let store = RecoveryStore::open(directory.path())?;
        let active = store.records_dir();
        let moved = store.root().join("moved");
        let destination = active.join("record.bin");
        let snapshot = snapshot_at(60, 8, 17, b"descriptor-bound recovery");
        let encoded = snapshot.encode();

        write_atomic_private_unix_with(
            &store,
            &destination,
            snapshot.instance_id(),
            &encoded,
            |stage: &Path| {
                let stage_name = stage
                    .file_name()
                    .expect("the reserved stage has a basename")
                    .to_owned();
                fs::rename(&active, &moved)?;
                fs::create_dir(&active)?;
                fs::write(active.join(&stage_name), b"rebound stage")?;
                fs::write(active.join("record.bin"), b"rebound destination")
            },
            || Ok(()),
        )?;

        assert_eq!(fs::read(moved.join("record.bin"))?, encoded);
        assert_eq!(fs::read(active.join("record.bin"))?, b"rebound destination");
        assert_eq!(
            fs::read(unix_recovery_stage_path(&active, snapshot.instance_id()))?,
            b"rebound stage"
        );
        assert!(!unix_recovery_stage_path(&moved, snapshot.instance_id()).exists());
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn injected_exchange_retains_displaced_sibling_after_parent_rebind() -> io::Result<()> {
        let directory = tempdir()?;
        let active = directory.path().join("active");
        let moved = directory.path().join("moved");
        fs::create_dir(&active)?;
        let destination = active.join("record.bin");
        let predecessor = snapshot_at(60, 2, 11, b"predecessor recovery");
        let predecessor_bytes = predecessor.encode();
        let intended = snapshot_at(60, 3, 12, b"intended recovery");
        let intended_bytes = intended.encode();
        fs::write(&destination, &predecessor_bytes)?;
        let rebound_stage = std::cell::RefCell::new(None);
        let rebound_backup = std::cell::RefCell::new(None);

        write_atomic_private_with_sync(
            &destination,
            intended.instance_id(),
            &intended_bytes,
            |stage, destination, backup| {
                let receipt = noter_platform::replace_existing(stage, destination, backup)?;
                fs::rename(&active, &moved)?;
                fs::create_dir(&active)?;
                fs::write(stage, b"rebound stage")?;
                let backup = backup.expect("recovery replacement reserves a backup name");
                fs::write(backup, b"rebound backup")?;
                rebound_stage.replace(Some(stage.to_path_buf()));
                rebound_backup.replace(Some(backup.to_path_buf()));
                Ok(receipt)
            },
            RecoveryParentSync::sync,
        )?;

        let rebound_stage = rebound_stage
            .into_inner()
            .expect("replacement should record the rebound stage");
        let rebound_backup = rebound_backup
            .into_inner()
            .expect("replacement should record the rebound backup");
        let stage_name = rebound_stage
            .file_name()
            .expect("stage path should have a filename");
        assert_eq!(fs::read(moved.join("record.bin"))?, intended_bytes);
        assert_eq!(fs::read(moved.join(stage_name))?, predecessor_bytes);
        assert_eq!(fs::read(rebound_stage)?, b"rebound stage");
        assert_eq!(fs::read(rebound_backup)?, b"rebound backup");
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn unix_recovery_retry_refuses_a_second_retained_stage() -> io::Result<()> {
        let directory = tempdir()?;
        let store = RecoveryStore::open(directory.path())?;
        let destination = store.records_dir().join("record.bin");
        let snapshot = snapshot_at(60, 4, 13, b"bounded retained recovery");
        let stage = unix_recovery_stage_path(&store.records_dir(), snapshot.instance_id());
        fs::write(&stage, b"retained partial recovery")?;

        let error = write_atomic_private_unix(
            &store,
            &destination,
            snapshot.instance_id(),
            &snapshot.encode(),
        )
        .expect_err("a retained stage must stop retries from accumulating artifacts");

        assert_eq!(error.kind(), io::ErrorKind::ResourceBusy);
        assert_eq!(fs::read(&stage)?, b"retained partial recovery");
        assert!(!destination.exists());
        let keyed: Vec<_> = fs::read_dir(store.records_dir())?
            .filter_map(Result::ok)
            .filter(|entry| keyed_temporary_instance(&entry.path()) == Some(snapshot.instance_id()))
            .collect();
        assert_eq!(keyed.len(), 1);
        Ok(())
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn atomic_recovery_parent_sync_failure_preserves_committed_record() -> io::Result<()> {
        let directory = tempdir()?;
        let destination = directory.path().join("record.bin");
        let snapshot = snapshot_at(60, 2, 11, b"committed before barrier failure");
        let bytes = snapshot.encode();

        let error = write_atomic_private_with_sync(
            &destination,
            snapshot.instance_id(),
            &bytes,
            |_stage, _destination, _backup| {
                panic!("an absent recovery destination must use exclusive installation")
            },
            |_parent_sync| Err(io::Error::other("injected parent barrier failure")),
        )
        .expect_err("a failed post-commit parent barrier must be reported");

        assert!(
            error
                .to_string()
                .contains("injected parent barrier failure")
        );
        assert_eq!(fs::read(&destination)?, bytes);
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn predecessor_open_distinguishes_absence_from_other_failures() -> io::Result<()> {
        assert!(classify_windows_predecessor_open(Err(io::ErrorKind::NotFound.into()))?.is_none());
        assert_eq!(
            classify_windows_predecessor_open(Err(io::ErrorKind::PermissionDenied.into()))
                .expect_err("access failure cannot mean an absent predecessor")
                .kind(),
            io::ErrorKind::PermissionDenied
        );
        let dir = tempdir()?;
        let path = dir.path().join("predecessor");
        fs::write(&path, b"previous recovery")?;
        assert!(
            classify_windows_predecessor_open(File::open(&path)).is_ok_and(|file| file.is_some())
        );
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn replacement_requires_both_opened_artifacts_to_match() -> io::Result<()> {
        let dir = tempdir()?;
        let paths = [
            dir.path().join("installed"),
            dir.path().join("backup"),
            dir.path().join("other"),
        ];
        for (path, bytes) in paths.iter().zip([b"new".as_slice(), b"old", b"other"]) {
            fs::write(path, bytes)?;
        }
        let observed = paths
            .iter()
            .map(|path| {
                inspect_windows_recovery_artifact(WindowsRecoveryArtifactAccess::PathOnly, path)
                    .map(|item| item.expect("fixture exists"))
            })
            .collect::<io::Result<Vec<_>>>()?;
        let [installed, backup, other] = observed.as_slice() else {
            panic!("three fixture observations")
        };
        assert!(windows_replacement_observations_match(
            *installed, *installed, *backup, *backup
        ));
        assert!(!windows_replacement_observations_match(
            *other, *installed, *backup, *backup
        ));
        assert!(!windows_replacement_observations_match(
            *installed, *installed, *other, *backup
        ));
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn staged_windows_write_refuses_an_unbound_parent_without_side_effects() -> io::Result<()> {
        let dir = tempdir()?;
        let store = RecoveryStore::open(dir.path())?;
        let outside = dir.path().join("outside").join("record.rec");
        let snapshot = snapshot_at(60, 23, 31, b"private recovery");

        assert_eq!(
            write_atomic_private_windows(
                &store,
                &outside,
                snapshot.instance_id(),
                &snapshot.encode(),
            )
            .unwrap_err()
            .kind(),
            io::ErrorKind::InvalidInput
        );
        assert!(!outside.parent().expect("parent").exists());
        let invalid_name = store.records_dir().join("record.rec:stream");
        assert_eq!(
            write_atomic_private_windows(
                &store,
                &invalid_name,
                snapshot.instance_id(),
                &snapshot.encode(),
            )
            .unwrap_err()
            .kind(),
            io::ErrorKind::InvalidInput
        );
        assert!(fs::read_dir(store.records_dir())?.next().is_none());
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn bound_windows_replacement_commits_new_record_and_retires_backup() -> io::Result<()> {
        let dir = tempdir()?;
        let store = RecoveryStore::open(dir.path())?;
        let predecessor = snapshot_at(70, 1, 1, b"previous recovery");
        let replacement = snapshot_at(70, 2, 2, b"latest recovery");
        let destination = store.record_path(predecessor.instance_id());
        store.persist(&predecessor)?;
        store.persist(&replacement)?;

        assert_eq!(fs::read(&destination)?, replacement.encode());
        for kind in [TemporaryArtifactKind::Stage, TemporaryArtifactKind::Backup] {
            let path = exclusive_stage_path(&store.records_dir(), predecessor.instance_id(), kind)?;
            assert!(!path.exists());
        }
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn occupied_windows_backup_refuses_replacement_before_staging() -> io::Result<()> {
        let dir = tempdir()?;
        let store = RecoveryStore::open(dir.path())?;
        let predecessor = snapshot_at(76, 1, 1, b"previous recovery");
        let replacement = snapshot_at(76, 2, 2, b"latest recovery");
        let destination = store.record_path(predecessor.instance_id());
        let stage = exclusive_stage_path(
            &store.records_dir(),
            predecessor.instance_id(),
            TemporaryArtifactKind::Stage,
        )?;
        let backup = exclusive_stage_path(
            &store.records_dir(),
            predecessor.instance_id(),
            TemporaryArtifactKind::Backup,
        )?;
        store.persist(&predecessor)?;
        fs::write(&backup, predecessor.encode())?;

        assert_eq!(
            store.persist(&replacement).unwrap_err().kind(),
            io::ErrorKind::ResourceBusy
        );
        assert!(!stage.exists());
        assert_eq!(fs::read(&destination)?, predecessor.encode());
        assert_eq!(fs::read(&backup)?, predecessor.encode());
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn failed_predecessor_barrier_retains_both_recovery_snapshots() -> io::Result<()> {
        let dir = tempdir()?;
        let store = RecoveryStore::open(dir.path())?;
        let predecessor = snapshot_at(71, 1, 1, b"previous recovery");
        let replacement = snapshot_at(71, 2, 2, b"latest recovery");
        let destination = store.record_path(predecessor.instance_id());
        let stage = exclusive_stage_path(
            &store.records_dir(),
            predecessor.instance_id(),
            TemporaryArtifactKind::Stage,
        )?;
        let backup = exclusive_stage_path(
            &store.records_dir(),
            predecessor.instance_id(),
            TemporaryArtifactKind::Backup,
        )?;
        store.persist(&predecessor)?;

        let error = write_atomic_private_windows_bound_with(
            &store,
            &destination,
            predecessor.instance_id(),
            &replacement.encode(),
            |point, directory| {
                if point == WindowsRecoveryBarrier::Backup {
                    return Err(io::Error::other("injected predecessor barrier failure"));
                }
                directory.sync().map(|_| ())
            },
        )
        .expect_err("a failed backup barrier must stop before stage installation");

        assert!(
            error
                .to_string()
                .contains("injected predecessor barrier failure")
        );
        assert!(!destination.exists());
        assert_eq!(fs::read(&stage)?, replacement.encode());
        assert_eq!(fs::read(&backup)?, predecessor.encode());
        let scan = store.scan_startup()?;
        let offers: Vec<_> = scan
            .entries()
            .iter()
            .filter_map(|entry| match entry.disposition() {
                RecoveryScanDisposition::Offer(offer) => Some(offer),
                RecoveryScanDisposition::Quarantine(_) => None,
            })
            .collect();
        assert_eq!(offers.len(), 1);
        assert_eq!(offers[0].metadata().revision(), replacement.revision());
        assert_eq!(offers[0].superseded().len(), 1);
        assert_eq!(
            store.persist(&replacement).unwrap_err().kind(),
            io::ErrorKind::ResourceBusy
        );
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn failed_new_record_barrier_retains_durable_predecessor_backup() -> io::Result<()> {
        let dir = tempdir()?;
        let store = RecoveryStore::open(dir.path())?;
        let predecessor = snapshot_at(72, 1, 1, b"previous recovery");
        let replacement = snapshot_at(72, 2, 2, b"latest recovery");
        let destination = store.record_path(predecessor.instance_id());
        let backup = exclusive_stage_path(
            &store.records_dir(),
            predecessor.instance_id(),
            TemporaryArtifactKind::Backup,
        )?;
        store.persist(&predecessor)?;

        let error = write_atomic_private_windows_bound_with(
            &store,
            &destination,
            predecessor.instance_id(),
            &replacement.encode(),
            |point, directory| {
                if point == WindowsRecoveryBarrier::Stage {
                    return Err(io::Error::other("injected new-record barrier failure"));
                }
                directory.sync().map(|_| ())
            },
        )
        .expect_err("a failed new-record barrier must retain the predecessor");

        assert!(
            error
                .to_string()
                .contains("injected new-record barrier failure")
        );
        assert_eq!(fs::read(&destination)?, replacement.encode());
        assert_eq!(fs::read(&backup)?, predecessor.encode());
        let scan = store.scan_startup()?;
        let offers: Vec<_> = scan
            .entries()
            .iter()
            .filter_map(|entry| match entry.disposition() {
                RecoveryScanDisposition::Offer(offer) => Some(offer),
                RecoveryScanDisposition::Quarantine(_) => None,
            })
            .collect();
        assert_eq!(offers.len(), 1);
        assert_eq!(offers[0].metadata().revision(), replacement.revision());
        assert_eq!(offers[0].superseded().len(), 1);
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn competed_windows_record_name_preserves_stage_backup_and_competitor() -> io::Result<()> {
        let dir = tempdir()?;
        let store = RecoveryStore::open(dir.path())?;
        let predecessor = snapshot_at(73, 1, 1, b"previous recovery");
        let replacement = snapshot_at(73, 2, 2, b"latest recovery");
        let destination = store.record_path(predecessor.instance_id());
        let stage = exclusive_stage_path(
            &store.records_dir(),
            predecessor.instance_id(),
            TemporaryArtifactKind::Stage,
        )?;
        let backup = exclusive_stage_path(
            &store.records_dir(),
            predecessor.instance_id(),
            TemporaryArtifactKind::Backup,
        )?;
        store.persist(&predecessor)?;

        let error = write_atomic_private_windows_bound_with(
            &store,
            &destination,
            predecessor.instance_id(),
            &replacement.encode(),
            |point, directory| {
                directory.sync()?;
                if point == WindowsRecoveryBarrier::Backup {
                    fs::write(&destination, b"competing recovery")?;
                }
                Ok(())
            },
        )
        .expect_err("a competing name must block exclusive stage installation");

        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&destination)?, b"competing recovery");
        assert_eq!(fs::read(&stage)?, replacement.encode());
        assert_eq!(fs::read(&backup)?, predecessor.encode());
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn failed_cleanup_barrier_keeps_the_committed_new_record() -> io::Result<()> {
        let dir = tempdir()?;
        let store = RecoveryStore::open(dir.path())?;
        let predecessor = snapshot_at(74, 1, 1, b"previous recovery");
        let replacement = snapshot_at(74, 2, 2, b"latest recovery");
        let destination = store.record_path(predecessor.instance_id());
        let backup = exclusive_stage_path(
            &store.records_dir(),
            predecessor.instance_id(),
            TemporaryArtifactKind::Backup,
        )?;
        store.persist(&predecessor)?;

        let error = write_atomic_private_windows_bound_with(
            &store,
            &destination,
            predecessor.instance_id(),
            &replacement.encode(),
            |point, directory| {
                if point == WindowsRecoveryBarrier::Cleanup {
                    return Err(io::Error::other("injected cleanup barrier failure"));
                }
                directory.sync().map(|_| ())
            },
        )
        .expect_err("a failed cleanup barrier must be reported");

        assert!(
            error
                .to_string()
                .contains("injected cleanup barrier failure")
        );
        assert_eq!(fs::read(&destination)?, replacement.encode());
        assert!(!backup.exists());
        let scan = store.scan_startup()?;
        let offers: Vec<_> = scan
            .entries()
            .iter()
            .filter_map(|entry| match entry.disposition() {
                RecoveryScanDisposition::Offer(offer) => Some(offer),
                RecoveryScanDisposition::Quarantine(_) => None,
            })
            .collect();
        assert_eq!(offers.len(), 1);
        assert_eq!(offers[0].metadata().revision(), replacement.revision());
        assert!(offers[0].superseded().is_empty());
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn failed_first_record_barrier_retains_the_installed_snapshot() -> io::Result<()> {
        let dir = tempdir()?;
        let store = RecoveryStore::open(dir.path())?;
        let snapshot = snapshot_at(75, 1, 1, b"first recovery");
        let destination = store.record_path(snapshot.instance_id());

        let error = write_atomic_private_windows_bound_with(
            &store,
            &destination,
            snapshot.instance_id(),
            &snapshot.encode(),
            |point, _| {
                assert_eq!(point, WindowsRecoveryBarrier::Stage);
                Err(io::Error::other("injected first-record barrier failure"))
            },
        )
        .expect_err("the first record must report its failed directory barrier");

        assert!(
            error
                .to_string()
                .contains("injected first-record barrier failure")
        );
        assert_eq!(fs::read(&destination)?, snapshot.encode());
        let scan = store.scan_startup()?;
        let offers: Vec<_> = scan
            .entries()
            .iter()
            .filter_map(|entry| match entry.disposition() {
                RecoveryScanDisposition::Offer(offer) => Some(offer),
                RecoveryScanDisposition::Quarantine(_) => None,
            })
            .collect();
        assert_eq!(offers.len(), 1);
        assert_eq!(offers[0].metadata().revision(), snapshot.revision());
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn opened_stage_install_collision_replaces_the_raced_record() -> io::Result<()> {
        let dir = tempdir()?;
        let store = RecoveryStore::open(dir.path())?;
        let snapshot = snapshot_at(61, 24, 32, b"intended recovery");
        let encoded = snapshot.encode();
        let destination = store.live_path(snapshot.instance_id());

        write_atomic_private_with_sync_and_create(
            RecoveryWriteRequest {
                destination: &destination,
                instance_id: snapshot.instance_id(),
                bytes: &encoded,
            },
            WindowsRecoveryArtifactAccess::Bound(&store),
            |stage| store.entry_create_private_new(stage),
            |file, _, destination| {
                let mut raced = store.entry_create_private_new(destination)?;
                raced.write_all(b"raced recovery")?;
                noter_platform::sync_file(&raced)?;
                drop(raced);
                let (directory, name) = store.windows_bound_entry(destination)?;
                directory.install_new_from_open(file, name)
            },
            noter_platform::replace_existing,
            RecoveryParentSync::sync,
        )?;

        assert_eq!(fs::read(&destination)?, encoded);
        assert_eq!(fs::read_dir(store.records_dir())?.count(), 1);
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn replacement_observation_uses_only_bound_recovery_entries() -> io::Result<()> {
        let parent = tempdir()?;
        let store = RecoveryStore::open(parent.path())?;
        let record = store.records_dir().join("bound.rec");
        let outside = parent.path().join("outside.rec");
        fs::write(&record, b"bound")?;
        fs::write(&outside, b"outside")?;
        let access = WindowsRecoveryArtifactAccess::Bound(&store);

        assert!(inspect_windows_recovery_artifact(access, &record)?.is_some());
        assert_eq!(
            inspect_windows_recovery_artifact(access, &outside)
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(
            open_windows_recovery_artifact_for_cleanup(access, &outside)
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(
            open_windows_recovery_artifact_for_ratification(access, &outside)
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(fs::read(&outside)?, b"outside");
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn bound_reconciliation_keeps_intended_destination_and_retires_verified_backup()
    -> io::Result<()> {
        let parent = tempdir()?;
        let store = RecoveryStore::open(parent.path())?;
        let stage = store.records_dir().join("record.stage");
        let destination = store.records_dir().join("record.rec");
        let backup = store.records_dir().join("record.backup");
        let intended = snapshot_at(62, 9, 21, b"intended recovery").encode();
        let predecessor = snapshot_at(62, 8, 20, b"predecessor recovery").encode();
        fs::write(&destination, &intended)?;
        fs::write(&backup, &predecessor)?;
        let access = WindowsRecoveryArtifactAccess::Bound(&store);
        let intended_observation = inspect_windows_recovery_artifact(access, &destination)?
            .expect("the intended destination exists");
        let expected =
            inspect_windows_recovery_artifact(access, &backup)?.expect("the backup exists");

        let parent_sync = reconcile_windows_recovery_replace(
            access,
            RecoveryStagedPaths {
                stage: &stage,
                destination: &destination,
                backup: &backup,
            },
            IntendedWindowsRecoveryContent::from_observation(intended_observation),
            expected,
            io::Error::other("injected replacement failure"),
        )
        .map_err(|failure| failure.error)?;
        assert_eq!(
            parent_sync.sync()?,
            noter_platform::ParentSyncOutcome::Unsupported
        );
        assert_eq!(fs::read(&destination)?, intended);
        assert!(!stage.exists());
        assert!(!backup.exists());
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn bound_reconciliation_installs_verified_stage_when_destination_is_absent() -> io::Result<()> {
        let parent = tempdir()?;
        let store = RecoveryStore::open(parent.path())?;
        let stage = store.records_dir().join("record.stage");
        let destination = store.records_dir().join("record.rec");
        let backup = store.records_dir().join("record.backup");
        let intended = snapshot_at(63, 9, 21, b"intended recovery").encode();
        let predecessor = snapshot_at(63, 8, 20, b"predecessor recovery").encode();
        fs::write(&stage, &intended)?;
        fs::write(&backup, &predecessor)?;
        let access = WindowsRecoveryArtifactAccess::Bound(&store);
        let intended_observation =
            inspect_windows_recovery_artifact(access, &stage)?.expect("the stage exists");
        let expected =
            inspect_windows_recovery_artifact(access, &backup)?.expect("the backup exists");

        let parent_sync = reconcile_windows_recovery_replace(
            access,
            RecoveryStagedPaths {
                stage: &stage,
                destination: &destination,
                backup: &backup,
            },
            IntendedWindowsRecoveryContent::from_observation(intended_observation),
            expected,
            io::Error::other("injected partial replacement"),
        )
        .map_err(|failure| failure.error)?;
        assert_eq!(
            parent_sync.sync()?,
            noter_platform::ParentSyncOutcome::Unsupported
        );
        assert_eq!(fs::read(&destination)?, intended);
        assert!(!stage.exists());
        assert!(!backup.exists());
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn bound_completion_refuses_a_stage_from_another_recovery_directory() -> io::Result<()> {
        let parent = tempdir()?;
        let store = RecoveryStore::open(parent.path())?;
        let stage = store.quarantine_dir().join("record.stage");
        let destination = store.records_dir().join("record.rec");
        fs::write(&stage, b"quarantined bytes")?;
        let access = WindowsRecoveryArtifactAccess::Bound(&store);
        let artifact = open_windows_recovery_artifact_for_cleanup(access, &stage)?
            .expect("the quarantine stage exists");

        assert_eq!(
            access
                .install_new_from_verified_stage(&stage, &destination, &artifact)
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(fs::read(&stage)?, b"quarantined bytes");
        assert!(!destination.exists());
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn replacement_refuses_a_rebound_stage_with_identical_bytes() -> io::Result<()> {
        let parent = tempdir()?;
        let stage = parent.path().join("record.stage");
        let moved_stage = parent.path().join("moved.stage");
        let destination = parent.path().join("record.rec");
        let backup = parent.path().join("record.backup");
        let bytes = snapshot_at(64, 9, 21, b"intended recovery").encode();

        let failure = commit_staged_record_with(
            RecoveryStagedPaths {
                stage: &stage,
                destination: &destination,
                backup: &backup,
            },
            &bytes,
            WindowsRecoveryArtifactAccess::PathOnly,
            noter_platform::create_private_new_file,
            |_, stage, _| {
                fs::rename(stage, &moved_stage)?;
                fs::write(stage, &bytes)?;
                Err(io::Error::from(io::ErrorKind::AlreadyExists))
            },
            |_, _, _| panic!("a rebound stage cannot be committed"),
        )
        .expect_err("replacement must stay bound to the original stage");

        assert_eq!(failure.error.kind(), io::ErrorKind::InvalidData);
        assert_eq!(fs::read(&stage)?, bytes);
        assert_eq!(fs::read(&moved_stage)?, bytes);
        assert!(!destination.exists());
        assert!(!backup.exists());
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn stage_snapshot_requires_both_exact_length_and_fingerprint() -> io::Result<()> {
        let parent = tempdir()?;
        let path = parent.path().join("record.stage");
        fs::write(&path, b"record")?;
        let file = noter_platform::open_existing_no_follow(&path)?;
        let observed = RecoveryArtifactObservation {
            identity: noter_platform::file_facts(&file)?.identity(),
            fingerprint: ContentFingerprint::from_bytes(b"record"),
            length: 6,
        };

        assert!(requested_windows_stage_matches(observed, b"record")?);
        assert!(!requested_windows_stage_matches(
            RecoveryArtifactObservation {
                length: 5,
                ..observed
            },
            b"record"
        )?);
        assert!(!requested_windows_stage_matches(observed, b"recor")?);
        assert!(!requested_windows_stage_matches(observed, b"recOrd")?);
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn successful_windows_replace_with_mismatched_destination_preserves_backup() -> io::Result<()> {
        let directory = tempdir()?;
        let destination = directory.path().join("record.bin");
        let predecessor = snapshot_at(60, 3, 12, b"predecessor recovery");
        let intended = snapshot_at(60, 4, 13, b"intended recovery");
        let unexpected = snapshot_at(60, 5, 14, b"unexpected recovery");
        let predecessor_bytes = predecessor.encode();
        let intended_bytes = intended.encode();
        let unexpected_bytes = unexpected.encode();
        fs::write(&destination, &predecessor_bytes)?;
        let artifact_paths = std::cell::RefCell::new(None);

        let error = write_atomic_private_windows_with(
            &destination,
            intended.instance_id(),
            &intended_bytes,
            |stage, destination, backup| {
                let backup = backup.expect("Windows replacement reserves a backup");
                artifact_paths.replace(Some((stage.to_path_buf(), backup.to_path_buf())));
                let receipt = noter_platform::replace_existing(stage, destination, Some(backup))?;
                fs::write(destination, &unexpected_bytes)?;
                Ok(receipt)
            },
        )
        .expect_err("post-success destination mismatch must fail closed");

        let (stage, backup) = artifact_paths
            .into_inner()
            .expect("the injected replacement should record its artifacts");
        assert!(
            error
                .to_string()
                .contains("could not be reconciled exactly")
        );
        assert_eq!(fs::read(&destination)?, unexpected_bytes);
        assert!(!stage.exists());
        assert_eq!(fs::read(&backup)?, predecessor_bytes);
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn successful_windows_replace_rejects_an_identical_rebound_destination() -> io::Result<()> {
        let directory = tempdir()?;
        let destination = directory.path().join("record.bin");
        let displaced_destination = directory.path().join("displaced-record.bin");
        let predecessor = snapshot_at(60, 6, 15, b"predecessor recovery");
        let intended = snapshot_at(60, 7, 16, b"intended recovery");
        let predecessor_bytes = predecessor.encode();
        let intended_bytes = intended.encode();
        fs::write(&destination, &predecessor_bytes)?;
        let artifact_paths = std::cell::RefCell::new(None);

        let error = write_atomic_private_windows_with(
            &destination,
            intended.instance_id(),
            &intended_bytes,
            |stage, destination, backup| {
                let backup = backup.expect("Windows replacement reserves a backup");
                artifact_paths.replace(Some((stage.to_path_buf(), backup.to_path_buf())));
                let receipt = noter_platform::replace_existing(stage, destination, Some(backup))?;
                fs::rename(destination, &displaced_destination)?;
                fs::write(destination, &intended_bytes)?;
                Ok(receipt)
            },
        )
        .expect_err("an identical pathname rebound must fail exact reconciliation");

        let (stage, backup) = artifact_paths
            .into_inner()
            .expect("the injected replacement should record its artifacts");
        assert!(
            error
                .to_string()
                .contains("could not be reconciled exactly")
        );
        assert_eq!(fs::read(&destination)?, intended_bytes);
        assert_eq!(fs::read(&displaced_destination)?, intended_bytes);
        assert!(!stage.exists());
        assert_eq!(fs::read(&backup)?, predecessor_bytes);
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn reconciled_windows_cleanup_deletes_only_the_verified_backup_handle() -> io::Result<()> {
        let directory = tempdir()?;
        let destination = directory.path().join("record.bin");
        let stage = directory.path().join("record.stage");
        let backup = directory.path().join("record.backup");
        let displaced_backup = directory.path().join("displaced.backup");
        let predecessor = snapshot_at(60, 6, 15, b"predecessor recovery").encode();
        let intended = snapshot_at(60, 7, 16, b"intended recovery").encode();
        fs::write(&destination, &intended)?;
        fs::write(&backup, &predecessor)?;
        let intended = IntendedWindowsRecoveryContent::from_observation(
            inspect_windows_recovery_artifact(
                WindowsRecoveryArtifactAccess::PathOnly,
                &destination,
            )?
            .expect("the intended destination should be inspectable"),
        );
        let expected =
            inspect_windows_recovery_artifact(WindowsRecoveryArtifactAccess::PathOnly, &backup)?
                .expect("the predecessor backup should be inspectable");
        let cause = io::Error::other("injected successful replacement");

        finalize_reconciled_windows_recovery_with_cleanup_hook(
            WindowsRecoveryArtifactAccess::PathOnly,
            RecoveryStagedPaths {
                stage: &stage,
                destination: &destination,
                backup: &backup,
            },
            intended,
            expected,
            &cause,
            true,
            || {
                fs::rename(&backup, &displaced_backup)?;
                fs::write(&backup, b"rebound backup")
            },
        )
        .map_err(|failure| failure.error)?;

        assert_eq!(
            fs::read(&destination)?,
            snapshot_at(60, 7, 16, b"intended recovery").encode()
        );
        assert!(!displaced_backup.exists());
        assert_eq!(fs::read(&backup)?, b"rebound backup");
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn reconciled_windows_cleanup_blocks_destination_rewrite() -> io::Result<()> {
        let directory = tempdir()?;
        let destination = directory.path().join("record.bin");
        let stage = directory.path().join("record.stage");
        let backup = directory.path().join("record.backup");
        let predecessor = snapshot_at(60, 9, 18, b"predecessor recovery").encode();
        let intended_bytes = snapshot_at(60, 10, 19, b"intended recovery").encode();
        let unexpected = snapshot_at(60, 11, 20, b"unexpected recovery").encode();
        fs::write(&destination, &intended_bytes)?;
        fs::write(&backup, &predecessor)?;
        let intended = IntendedWindowsRecoveryContent::from_observation(
            inspect_windows_recovery_artifact(
                WindowsRecoveryArtifactAccess::PathOnly,
                &destination,
            )?
            .expect("the intended destination should be inspectable"),
        );
        let expected =
            inspect_windows_recovery_artifact(WindowsRecoveryArtifactAccess::PathOnly, &backup)?
                .expect("the predecessor backup should be inspectable");
        let cause = io::Error::other("injected successful replacement");

        finalize_reconciled_windows_recovery_with_cleanup_hook(
            WindowsRecoveryArtifactAccess::PathOnly,
            RecoveryStagedPaths {
                stage: &stage,
                destination: &destination,
                backup: &backup,
            },
            intended,
            expected,
            &cause,
            true,
            || {
                assert!(
                    fs::write(&destination, &unexpected).is_err(),
                    "ratification must deny an in-place destination rewrite"
                );
                Ok(())
            },
        )
        .map_err(|failure| failure.error)?;

        assert_eq!(fs::read(&destination)?, intended_bytes);
        assert!(!backup.exists());
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn windows_retry_refuses_to_accumulate_retained_recovery_artifacts() -> io::Result<()> {
        let directory = tempdir()?;
        let destination = directory.path().join("record.bin");
        let predecessor = snapshot_at(60, 14, 23, b"predecessor recovery");
        let intended = snapshot_at(60, 15, 24, b"intended recovery");
        fs::write(&destination, predecessor.encode())?;
        let stage = exclusive_stage_path(
            directory.path(),
            intended.instance_id(),
            TemporaryArtifactKind::Stage,
        )?;
        let backup = exclusive_stage_path(
            directory.path(),
            intended.instance_id(),
            TemporaryArtifactKind::Backup,
        )?;
        let cleanup_blocker = std::cell::RefCell::new(None);

        let first = write_atomic_private_with_sync(
            &destination,
            intended.instance_id(),
            &intended.encode(),
            |stage, destination, backup| {
                fs::rename(destination, backup.expect("replacement reserves a backup"))?;
                fs::rename(stage, destination)?;
                cleanup_blocker.replace(Some(noter_platform::open_for_reconciliation(
                    backup.expect("replacement reserves a backup"),
                )?));
                Err(io::Error::other("injected post-commit cleanup failure"))
            },
            |_| panic!("an uncertain replacement must not reach parent sync"),
        )
        .expect_err("the blocked exact backup cleanup must fail closed");
        assert_ne!(first.kind(), io::ErrorKind::ResourceBusy);
        assert!(!stage.exists());
        assert!(backup.exists());

        let second = write_atomic_private_with_sync(
            &destination,
            intended.instance_id(),
            &intended.encode(),
            |_stage, _destination, _backup| {
                panic!("a retained deterministic slot must stop replacement")
            },
            |_| panic!("a retained deterministic slot must stop parent sync"),
        )
        .expect_err("a retained backup must gate repeated scheduled retries");
        assert_eq!(second.kind(), io::ErrorKind::ResourceBusy);
        let retained: Vec<_> = fs::read_dir(directory.path())?
            .filter_map(Result::ok)
            .filter(|entry| keyed_temporary_instance(&entry.path()) == Some(intended.instance_id()))
            .collect();
        assert_eq!(retained.len(), 1);
        assert_eq!(fs::read(&destination)?, intended.encode());

        drop(cleanup_blocker.into_inner());
        fs::remove_file(backup)?;
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn reconciled_windows_cleanup_blocks_destination_path_rebind() -> io::Result<()> {
        let directory = tempdir()?;
        let destination = directory.path().join("record.bin");
        let displaced = directory.path().join("displaced.bin");
        let stage = directory.path().join("record.stage");
        let backup = directory.path().join("record.backup");
        let predecessor = snapshot_at(60, 12, 21, b"predecessor recovery").encode();
        let intended_bytes = snapshot_at(60, 13, 22, b"intended recovery").encode();
        fs::write(&destination, &intended_bytes)?;
        fs::write(&backup, &predecessor)?;
        let intended = IntendedWindowsRecoveryContent::from_observation(
            inspect_windows_recovery_artifact(
                WindowsRecoveryArtifactAccess::PathOnly,
                &destination,
            )?
            .expect("the intended destination should be inspectable"),
        );
        let expected =
            inspect_windows_recovery_artifact(WindowsRecoveryArtifactAccess::PathOnly, &backup)?
                .expect("the predecessor backup should be inspectable");
        let cause = io::Error::other("injected successful replacement");

        finalize_reconciled_windows_recovery_with_cleanup_hook(
            WindowsRecoveryArtifactAccess::PathOnly,
            RecoveryStagedPaths {
                stage: &stage,
                destination: &destination,
                backup: &backup,
            },
            intended,
            expected,
            &cause,
            true,
            || {
                assert!(
                    fs::rename(&destination, &displaced).is_err(),
                    "ratification must deny a destination pathname rebind"
                );
                Ok(())
            },
        )
        .map_err(|failure| failure.error)?;

        assert_eq!(fs::read(&destination)?, intended_bytes);
        assert!(!displaced.exists());
        assert!(!backup.exists());
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn windows_stage_cleanup_deletes_only_the_verified_open_object() -> io::Result<()> {
        let directory = tempdir()?;
        let stage = directory.path().join("record.stage");
        let displaced_stage = directory.path().join("displaced.stage");
        fs::write(&stage, snapshot_at(60, 8, 17, b"verified stage").encode())?;
        let artifact = open_windows_recovery_artifact_for_cleanup(
            WindowsRecoveryArtifactAccess::PathOnly,
            &stage,
        )?
        .expect("the recovery stage should be inspectable");

        fs::rename(&stage, &displaced_stage)?;
        fs::write(&stage, b"rebound stage")?;
        delete_verified_windows_recovery_artifact(artifact)?;

        assert!(!displaced_stage.exists());
        assert_eq!(fs::read(&stage)?, b"rebound stage");
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn windows_recovery_artifact_opening_classifies_each_outcome() -> io::Result<()> {
        use std::os::windows::fs::OpenOptionsExt as _;

        let directory = tempdir()?;
        let present = directory.path().join("present.rec");
        let missing = directory.path().join("missing.rec");
        let blocked = directory.path().join("blocked.rec");
        let bytes = snapshot_at(60, 20, 29, b"bound recovery content").encode();
        fs::write(&present, &bytes)?;
        fs::write(&blocked, &bytes)?;

        let cleanup = open_windows_recovery_artifact_for_cleanup(
            WindowsRecoveryArtifactAccess::PathOnly,
            &present,
        )?
        .expect("an existing regular recovery artifact must open for cleanup");
        assert_eq!(cleanup.observation.length, bytes.len() as u64);
        assert_eq!(
            cleanup.observation.fingerprint,
            ContentFingerprint::from_bytes(&bytes)
        );
        drop(cleanup);

        let ratification = open_windows_recovery_artifact_for_ratification(
            WindowsRecoveryArtifactAccess::PathOnly,
            &present,
        )?
        .expect("an existing regular recovery artifact must open for ratification");
        assert_eq!(ratification.observation.length, bytes.len() as u64);
        assert_eq!(
            ratification.observation.fingerprint,
            ContentFingerprint::from_bytes(&bytes)
        );
        drop(ratification);

        assert!(
            open_windows_recovery_artifact_for_cleanup(
                WindowsRecoveryArtifactAccess::PathOnly,
                &missing
            )?
            .is_none()
        );
        assert!(
            open_windows_recovery_artifact_for_ratification(
                WindowsRecoveryArtifactAccess::PathOnly,
                &missing
            )?
            .is_none()
        );

        let exclusive = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0)
            .open(&blocked)?;
        let cleanup_error = open_windows_recovery_artifact_for_cleanup(
            WindowsRecoveryArtifactAccess::PathOnly,
            &blocked,
        )
        .expect_err("a sharing failure must not be classified as a missing artifact");
        assert_ne!(cleanup_error.kind(), io::ErrorKind::NotFound);
        let ratification_error = open_windows_recovery_artifact_for_ratification(
            WindowsRecoveryArtifactAccess::PathOnly,
            &blocked,
        )
        .expect_err("a sharing failure must not be classified as a missing artifact");
        assert_ne!(ratification_error.kind(), io::ErrorKind::NotFound);
        drop(exclusive);
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn windows_recovery_observation_binds_content_length_and_single_link() -> io::Result<()> {
        let directory = tempdir()?;
        let primary = directory.path().join("primary.rec");
        let other = directory.path().join("other.rec");
        let alias = directory.path().join("primary-alias.rec");
        let bytes = snapshot_at(60, 21, 30, b"exact observed recovery").encode();
        fs::write(&primary, &bytes)?;
        fs::write(&other, b"different recovery bytes")?;

        let file = noter_platform::open_existing_no_follow(&primary)?;
        let facts = noter_platform::file_facts(&file)?;
        let observation = observe_windows_recovery_artifact(
            WindowsRecoveryArtifactAccess::PathOnly,
            &primary,
            &file,
        )?;
        assert_eq!(observation.identity, facts.identity());
        assert_eq!(observation.length, bytes.len() as u64);
        assert_eq!(
            observation.fingerprint,
            ContentFingerprint::from_bytes(&bytes)
        );

        let other_file = noter_platform::open_existing_no_follow(&other)?;
        let other_facts = noter_platform::file_facts(&other_file)?;
        let wrong_facts =
            fingerprint_bound_open_windows_file(&file, other_facts, bytes.len() as u64)
                .expect_err("a different file identity must fail bound fingerprinting");
        assert_eq!(wrong_facts.kind(), io::ErrorKind::InvalidData);
        let wrong_length = fingerprint_bound_open_windows_file(
            &file,
            facts,
            u64::try_from(bytes.len())
                .expect("fixture length")
                .saturating_add(1),
        )
        .expect_err("a different expected length must fail bound fingerprinting");
        assert_eq!(wrong_length.kind(), io::ErrorKind::InvalidData);
        drop(file);

        fs::hard_link(&primary, &alias)?;
        let linked_file = noter_platform::open_existing_no_follow(&primary)?;
        let linked = observe_windows_recovery_artifact(
            WindowsRecoveryArtifactAccess::PathOnly,
            &primary,
            &linked_file,
        )
        .expect_err("a multiply linked recovery artifact is not private");
        assert_eq!(linked.kind(), io::ErrorKind::InvalidData);
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn windows_recovery_artifact_labels_are_exact() {
        assert_eq!(
            windows_recovery_artifact_label(
                Path::new(r"C:\recovery\snapshot.stage"),
                "fallback stage"
            ),
            "`snapshot.stage`"
        );
        assert_eq!(
            windows_recovery_artifact_label(Path::new(r"C:\"), "fallback stage"),
            "fallback stage"
        );
    }

    #[cfg(windows)]
    #[test]
    fn documented_windows_partial_recovery_replace_is_completed_safely() -> io::Result<()> {
        const ERROR_UNABLE_TO_MOVE_REPLACEMENT_2: i32 = 1_177;

        let dir = tempdir()?;
        let destination = dir.path().join("record.bin");
        let predecessor = snapshot_at(61, 1, 10, b"predecessor recovery");
        let intended = snapshot_at(61, 2, 11, b"intended recovery");
        let predecessor_bytes = predecessor.encode();
        let intended_bytes = intended.encode();
        fs::write(&destination, &predecessor_bytes)?;
        let artifact_paths = std::cell::RefCell::new(None);

        write_atomic_private_windows_with(
            &destination,
            intended.instance_id(),
            &intended_bytes,
            |stage, destination, backup| {
                let backup = backup.expect("Windows replacement reserves a backup");
                artifact_paths.replace(Some((stage.to_path_buf(), backup.to_path_buf())));
                fs::rename(destination, backup)?;
                Err(io::Error::from_raw_os_error(
                    ERROR_UNABLE_TO_MOVE_REPLACEMENT_2,
                ))
            },
        )?;

        let (stage, backup) = artifact_paths
            .into_inner()
            .expect("the injected replacement should record its artifacts");
        assert_eq!(fs::read(&destination)?, intended_bytes);
        assert!(matches!(
            validate_recovery_record(&fs::read(&destination)?),
            RecoveryStartupDisposition::Offer(_)
        ));
        assert!(!stage.exists());
        assert!(!backup.exists());
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn unexplained_windows_partial_recovery_state_preserves_valid_snapshots() -> io::Result<()> {
        const ERROR_UNABLE_TO_MOVE_REPLACEMENT_2: i32 = 1_177;

        let dir = tempdir()?;
        let destination = dir.path().join("record.bin");
        let predecessor = snapshot_at(62, 1, 10, b"predecessor recovery");
        let intended = snapshot_at(62, 2, 11, b"intended recovery");
        let predecessor_bytes = predecessor.encode();
        let intended_bytes = intended.encode();
        fs::write(&destination, &predecessor_bytes)?;
        let artifact_paths = std::cell::RefCell::new(None);

        let error = write_atomic_private_windows_with(
            &destination,
            intended.instance_id(),
            &intended_bytes,
            |stage, destination, backup| {
                let backup = backup.expect("Windows replacement reserves a backup");
                artifact_paths.replace(Some((stage.to_path_buf(), backup.to_path_buf())));
                fs::remove_file(destination)?;
                Err(io::Error::from_raw_os_error(
                    ERROR_UNABLE_TO_MOVE_REPLACEMENT_2,
                ))
            },
        )
        .expect_err("an unexplained partial replacement must remain an error");

        let (stage, backup) = artifact_paths
            .into_inner()
            .expect("the injected replacement should record its artifacts");
        assert!(error.to_string().contains("were preserved when present"));
        assert!(!destination.exists());
        assert_eq!(fs::read(&stage)?, intended_bytes);
        assert!(matches!(
            validate_recovery_record(&fs::read(&stage)?),
            RecoveryStartupDisposition::Offer(_)
        ));
        assert!(!backup.exists());
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn unchanged_windows_replace_failure_cleans_only_the_intended_stage() -> io::Result<()> {
        const ERROR_ACCESS_DENIED: i32 = 5;

        let dir = tempdir()?;
        let destination = dir.path().join("record.bin");
        let predecessor = snapshot_at(63, 1, 10, b"predecessor recovery");
        let intended = snapshot_at(63, 2, 11, b"intended recovery");
        let predecessor_bytes = predecessor.encode();
        let intended_bytes = intended.encode();
        fs::write(&destination, &predecessor_bytes)?;
        let artifact_paths = std::cell::RefCell::new(None);

        write_atomic_private_windows_with(
            &destination,
            intended.instance_id(),
            &intended_bytes,
            |stage, _destination, backup| {
                let backup = backup.expect("Windows replacement reserves a backup");
                artifact_paths.replace(Some((stage.to_path_buf(), backup.to_path_buf())));
                Err(io::Error::from_raw_os_error(ERROR_ACCESS_DENIED))
            },
        )
        .expect_err("a proven non-commit must return the replacement error");

        let (stage, backup) = artifact_paths
            .into_inner()
            .expect("the injected replacement should record its artifacts");
        assert_eq!(fs::read(&destination)?, predecessor_bytes);
        assert!(!stage.exists());
        assert!(!backup.exists());
        Ok(())
    }

    /// A missing artifact is absence; any other failure must stay an error.
    ///
    /// Startup review calls this for every candidate path. Collapsing a real
    /// access failure into "not present" would silently drop a recovery record
    /// the user still needs, so both sides of the guard are exercised here.
    #[cfg(windows)]
    #[test]
    fn windows_artifact_inspection_separates_absence_from_failure() -> io::Result<()> {
        use std::os::windows::fs::OpenOptionsExt;

        let dir = tempdir()?;

        // Absent path: reported as no artifact, not as an error.
        let missing = dir.path().join("not-created.rec");
        assert!(
            inspect_windows_recovery_artifact(WindowsRecoveryArtifactAccess::PathOnly, &missing)?
                .is_none()
        );

        // Present path: reported as an artifact.
        let present = dir.path().join("present.rec");
        fs::write(&present, b"recovery artifact bytes")?;
        assert!(
            inspect_windows_recovery_artifact(WindowsRecoveryArtifactAccess::PathOnly, &present)?
                .is_some()
        );

        // Present but unopenable: a sharing violation is not absence.
        let locked = dir.path().join("locked.rec");
        fs::write(&locked, b"recovery artifact bytes")?;
        let _exclusive = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&locked)?;
        let error =
            inspect_windows_recovery_artifact(WindowsRecoveryArtifactAccess::PathOnly, &locked)
                .expect_err("a denied open must not be reported as a missing artifact");
        assert_ne!(error.kind(), io::ErrorKind::NotFound);

        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn unexplained_nonpartial_windows_replace_failure_preserves_every_snapshot() -> io::Result<()> {
        const ERROR_ACCESS_DENIED: i32 = 5;

        let dir = tempdir()?;
        let destination = dir.path().join("record.bin");
        let predecessor = snapshot_at(64, 1, 10, b"predecessor recovery");
        let intended = snapshot_at(64, 2, 11, b"intended recovery");
        let unexpected = snapshot_at(64, 3, 12, b"unexpected concurrent recovery");
        let predecessor_bytes = predecessor.encode();
        let intended_bytes = intended.encode();
        let unexpected_bytes = unexpected.encode();
        fs::write(&destination, &predecessor_bytes)?;
        let artifact_paths = std::cell::RefCell::new(None);

        let error = write_atomic_private_windows_with(
            &destination,
            intended.instance_id(),
            &intended_bytes,
            |stage, destination, backup| {
                let backup = backup.expect("Windows replacement reserves a backup");
                artifact_paths.replace(Some((stage.to_path_buf(), backup.to_path_buf())));
                fs::rename(destination, backup)?;
                fs::write(destination, &unexpected_bytes)?;
                Err(io::Error::from_raw_os_error(ERROR_ACCESS_DENIED))
            },
        )
        .expect_err("an unexplained replacement failure must remain an error");

        let (stage, backup) = artifact_paths
            .into_inner()
            .expect("the injected replacement should record its artifacts");
        assert!(error.to_string().contains("were preserved when present"));
        for bytes in [
            fs::read(&destination)?,
            fs::read(&stage)?,
            fs::read(&backup)?,
        ] {
            assert!(matches!(
                validate_recovery_record(&bytes),
                RecoveryStartupDisposition::Offer(_)
            ));
        }
        assert_eq!(fs::read(&destination)?, unexpected_bytes);
        assert_eq!(fs::read(&stage)?, intended_bytes);
        assert_eq!(fs::read(&backup)?, predecessor_bytes);
        Ok(())
    }

    #[test]
    fn startup_coalesces_interrupted_replacement_to_newest_revision() -> io::Result<()> {
        let dir = tempdir()?;
        let store = RecoveryStore::open(dir.path())?;
        let old = snapshot_at(7, 1, 10, b"old recovery");
        let newest = snapshot_at(7, 2, 11, b"new recovery");
        store.persist(&newest)?;
        let retained_stage = store.records_dir().join(".noter-recovery-interrupted.tmp");
        fs::write(&retained_stage, old.encode())?;

        let entries = store.scan_startup()?;
        let offers: Vec<_> = entries
            .iter()
            .filter_map(|entry| match entry.disposition() {
                RecoveryScanDisposition::Offer(offer) => Some(offer),
                RecoveryScanDisposition::Quarantine(_) => None,
            })
            .collect();
        assert_eq!(offers.len(), 1);
        assert_eq!(offers[0].metadata().revision(), Revision::new(2));
        assert_eq!(
            store.load_record(offers[0].primary())?.content(),
            b"new recovery"
        );
        assert_eq!(offers[0].superseded().len(), 1);
        let entry = entries
            .into_entries()
            .pop()
            .expect("one coalesced recovery offer");
        let (_, RecoveryScanDisposition::Offer(offer)) = entry.into_parts() else {
            panic!("expected coalesced recovery offer");
        };
        for handle in offer.into_cleanup_handles() {
            store.delete_offered_record(handle)?;
        }
        assert!(!retained_stage.exists());
        Ok(())
    }

    #[test]
    fn same_instance_with_different_documents_remains_incomparable() -> io::Result<()> {
        let dir = tempdir()?;
        let store = RecoveryStore::open(dir.path())?;
        let first = snapshot_with_document(1, 7, 1, 1, b"first document");
        let second = snapshot_with_document(2, 7, 2, 2, b"second document");
        fs::write(store.record_path(first.instance_id()), first.encode())?;
        fs::write(
            store.records_dir().join("same-instance-other-document.rec"),
            second.encode(),
        )?;

        let scan = store.scan_startup()?;

        assert_eq!(
            scan.iter()
                .filter(|entry| matches!(entry.disposition(), RecoveryScanDisposition::Offer(_)))
                .count(),
            2
        );
        Ok(())
    }

    #[test]
    fn same_instance_equal_revision_with_different_content_remains_incomparable() -> io::Result<()>
    {
        let dir = tempdir()?;
        let store = RecoveryStore::open(dir.path())?;
        let first = snapshot_at(7, 3, 3, b"first branch");
        let second = snapshot_at(7, 3, 3, b"second branch");
        fs::write(store.record_path(first.instance_id()), first.encode())?;
        fs::write(
            store.records_dir().join("same-revision-other-content.rec"),
            second.encode(),
        )?;

        let scan = store.scan_startup()?;

        assert_eq!(
            scan.iter()
                .filter(|entry| matches!(entry.disposition(), RecoveryScanDisposition::Offer(_)))
                .count(),
            2
        );
        Ok(())
    }

    #[test]
    fn startup_coalesces_restore_successors_by_document_lineage() -> io::Result<()> {
        let dir = tempdir()?;
        let store = RecoveryStore::open(dir.path())?;
        let predecessor = snapshot_at(3, 20, 9_999, b"same recovered text");
        let successor = RecoverySnapshot::try_new_with_lineage(
            RecoverySnapshotParts {
                document_id: predecessor.document_id(),
                instance_id: RecoveryInstanceId::new([4; 16]),
                revision: Revision::new(0),
                created_at: RecoveryWallTime::from_unix_millis(2),
                updated_at: RecoveryWallTime::from_unix_millis(1),
                original_path: b"memo.txt".to_vec(),
                bom: Bom::Absent,
                encoding: Encoding::Utf8,
                selection: Selection::caret(1),
                content: b"same recovered text".to_vec(),
            },
            RecoveryLineageGeneration::new(1),
            Some(predecessor.instance_id()),
        )
        .expect("causal successor");
        store.persist(&predecessor)?;
        store.persist(&successor)?;

        let entries = store.scan_startup()?;
        let offers: Vec<_> = entries
            .iter()
            .filter_map(|entry| match entry.disposition() {
                RecoveryScanDisposition::Offer(offer) => Some(offer),
                RecoveryScanDisposition::Quarantine(_) => None,
            })
            .collect();
        assert_eq!(offers.len(), 1);
        assert_eq!(offers[0].metadata().instance_id(), successor.instance_id());
        assert_eq!(offers[0].superseded().len(), 1);
        Ok(())
    }

    #[test]
    fn incomparable_v2_and_legacy_branches_remain_separate_offers() -> io::Result<()> {
        let dir = tempdir()?;
        let store = RecoveryStore::open(dir.path())?;
        let first = snapshot_with_document(12, 1, 5, 9_999, b"first branch");
        let second = snapshot_with_document(12, 2, 1, 1, b"second branch");
        store.persist(&first)?;
        store.persist(&second)?;

        let scan = store.scan_startup()?;
        let v2_offers: Vec<_> = scan
            .iter()
            .filter_map(|entry| match entry.disposition() {
                RecoveryScanDisposition::Offer(offer) => Some(offer),
                RecoveryScanDisposition::Quarantine(_) => None,
            })
            .collect();
        assert_eq!(v2_offers.len(), 2);
        assert!(v2_offers.iter().all(|offer| offer.superseded().is_empty()));
        drop(scan);

        let legacy_one = snapshot_with_document(13, 3, 5, 9_999, b"legacy one");
        let legacy_two = snapshot_with_document(13, 4, 1, 1, b"legacy two");
        fs::write(
            store.records_dir().join("legacy-one.rec"),
            encode_v1(&legacy_one),
        )?;
        fs::write(
            store.records_dir().join("legacy-two.rec"),
            encode_v1(&legacy_two),
        )?;
        let scan = store.scan_startup()?;
        let legacy_offers = scan
            .iter()
            .filter_map(|entry| match entry.disposition() {
                RecoveryScanDisposition::Offer(offer) if offer.metadata().schema_version() == 1 => {
                    Some(offer)
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(legacy_offers.len(), 2);
        assert!(
            legacy_offers
                .iter()
                .all(|offer| offer.metadata().lineage_generation().is_none())
        );
        Ok(())
    }

    #[test]
    fn legacy_metadata_cannot_suppress_a_current_recovery_record() -> io::Result<()> {
        let dir = tempdir()?;
        let store = RecoveryStore::open(dir.path())?;
        let genuine = snapshot_with_document(15, 15, 5, 5, b"genuine newest bytes");
        store.persist(&genuine)?;
        let legacy = snapshot_with_document(15, 15, 6, 6, b"legacy alternate bytes");
        fs::write(
            store.records_dir().join("legacy-alternate.rec"),
            encode_v1(&legacy),
        )?;

        let scan = store.scan_startup()?;
        let offers = scan
            .iter()
            .filter_map(|entry| match entry.disposition() {
                RecoveryScanDisposition::Offer(offer) => Some(offer),
                RecoveryScanDisposition::Quarantine(_) => None,
            })
            .collect::<Vec<_>>();

        assert_eq!(offers.len(), 2);
        assert!(offers.iter().all(|offer| offer.superseded().is_empty()));
        let mut schemas = offers
            .iter()
            .map(|offer| offer.metadata().schema_version())
            .collect::<Vec<_>>();
        schemas.sort_unstable();
        assert_eq!(schemas, [1, RECOVERY_SCHEMA_VERSION]);
        Ok(())
    }

    #[test]
    fn exact_handle_rejects_path_replacement_for_load_and_delete() -> io::Result<()> {
        let dir = tempdir()?;
        let store = RecoveryStore::open(dir.path())?;
        let original = sample_snapshot(14, b"original bytes");
        store.persist(&original)?;
        let scan = store.scan_startup()?;
        assert_eq!(load_offer(&store, &scan[0])?.content(), b"original bytes");

        let replacement = snapshot_with_document(14, 14, 99, 99, b"replacement bytes");
        store.persist(&replacement)?;
        let error = load_offer(&store, &scan[0]).expect_err("replacement must invalidate handle");
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);

        let entry = scan.into_entries().pop().expect("one offer");
        let (_, RecoveryScanDisposition::Offer(offer)) = entry.into_parts() else {
            panic!("expected offer");
        };
        let handle = offer.into_cleanup_handles().pop().expect("primary handle");
        assert!(store.delete_offered_record(handle).is_err());
        let encoded = fs::read(store.record_path(replacement.instance_id()))?;
        let RecoveryStartupDisposition::Offer(record) = validate_recovery_record(&encoded) else {
            panic!("replacement must remain valid");
        };
        assert_eq!(record.content(), b"replacement bytes");
        Ok(())
    }

    #[test]
    fn exact_quarantine_refuses_a_replaced_pathname() -> io::Result<()> {
        let dir = tempdir()?;
        let store = RecoveryStore::open(dir.path())?;
        let path = store.records_dir().join("damaged.rec");
        let damaged = b"not a recovery record";
        fs::write(&path, damaged)?;
        let opened = open_recovery_candidate(&store, &path).expect("bind damaged fixture");

        fs::remove_file(&path)?;
        let replacement = sample_snapshot(42, b"valid replacement").encode();
        fs::write(&path, &replacement)?;

        assert!(quarantine_bound_file(&store, &path, &opened, damaged).is_err());
        assert_eq!(fs::read(&path)?, replacement);
        assert!(fs::read_dir(store.quarantine_dir())?.next().is_none());
        Ok(())
    }

    #[test]
    fn quarantine_parent_sync_failure_retains_the_bound_source() -> io::Result<()> {
        let dir = tempdir()?;
        let store = RecoveryStore::open(dir.path())?;
        let path = store.records_dir().join("damaged.rec");
        let damaged = b"damaged recovery bytes";
        fs::write(&path, damaged)?;
        let opened = open_recovery_candidate(&store, &path).expect("bind damaged fixture");
        let quarantine_parent = store.quarantine_dir();
        let sync_calls = std::cell::RefCell::new(Vec::new());

        let error = quarantine_bound_file_with(
            &store,
            &path,
            &opened,
            damaged,
            |candidate| -> io::Result<noter_platform::ParentSyncOutcome> {
                sync_calls.borrow_mut().push(
                    candidate
                        .parent()
                        .expect("quarantine candidate has a parent")
                        .to_path_buf(),
                );
                Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "injected quarantine parent sync failure",
                ))
            },
        )
        .expect_err("source deletion must wait for quarantine parent durability");

        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(sync_calls.into_inner(), [quarantine_parent]);
        assert_eq!(fs::read(&path)?, damaged);
        let quarantined: Vec<_> =
            fs::read_dir(store.quarantine_dir())?.collect::<Result<_, _>>()?;
        assert_eq!(quarantined.len(), 1);
        assert_eq!(fs::read(quarantined[0].path())?, damaged);
        drop(opened);
        let reopened = open_recovery_candidate(&store, &path).expect("rebind retained source");
        let retry = quarantine_bound_file_with(&store, &path, &reopened, damaged, |_| {
            panic!("a retained copy must stop the retry before another barrier")
        })
        .expect_err("the same failed source must not create another quarantine copy");
        assert_eq!(retry.kind(), io::ErrorKind::ResourceBusy);
        assert_eq!(fs::read(&path)?, damaged);
        assert_eq!(fs::read_dir(store.quarantine_dir())?.count(), 1);
        Ok(())
    }

    #[test]
    fn distinct_quarantine_sources_with_equal_bytes_use_distinct_slots() -> io::Result<()> {
        let dir = tempdir()?;
        let store = RecoveryStore::open(dir.path())?;
        let damaged = b"same damaged bytes";
        let paths = [
            store.records_dir().join("first.rec"),
            store.records_dir().join("second.rec"),
        ];
        for path in &paths {
            fs::write(path, damaged)?;
        }
        let opened = paths
            .iter()
            .map(|path| open_recovery_candidate(&store, path).expect("bind damaged fixture"))
            .collect::<Vec<_>>();
        assert_ne!(opened[0].facts.identity(), opened[1].facts.identity());
        let mut destinations = Vec::new();
        for (path, opened) in paths.iter().zip(&opened) {
            let (destination, cleanup_error) =
                quarantine_bound_file_with(&store, path, opened, damaged, |_| {
                    Ok(noter_platform::ParentSyncOutcome::Unsupported)
                })?;
            assert!(cleanup_error.is_none());
            destinations.push(destination);
        }
        assert_ne!(destinations[0], destinations[1]);
        assert_eq!(fs::read_dir(store.quarantine_dir())?.count(), 2);
        Ok(())
    }

    #[test]
    fn quarantine_slot_key_binds_name_and_bytes_independently() -> io::Result<()> {
        let dir = tempdir()?;
        let source = dir.path().join("source.rec");
        fs::write(&source, b"source")?;
        let opened = noter_platform::open_existing_no_follow(&source)?;
        let identity = noter_platform::file_facts(&opened)?.identity();
        let first = quarantine_copy_name(Path::new("first.rec"), identity, b"damaged")?;

        assert_eq!(
            first,
            quarantine_copy_name(Path::new("first.rec"), identity, b"damaged")?
        );
        assert_ne!(
            first,
            quarantine_copy_name(Path::new("other.rec"), identity, b"damaged")?
        );
        assert_ne!(
            first,
            quarantine_copy_name(Path::new("first.rec"), identity, b"changed")?
        );
        Ok(())
    }

    #[test]
    fn source_parent_sync_failure_is_a_cleanup_warning_after_quarantine() -> io::Result<()> {
        let dir = tempdir()?;
        let store = RecoveryStore::open(dir.path())?;
        let path = store.records_dir().join("damaged.rec");
        let damaged = b"damaged recovery bytes";
        fs::write(&path, damaged)?;
        let opened = open_recovery_candidate(&store, &path).expect("bind damaged fixture");
        let quarantine_parent = store.quarantine_dir();
        let source_parent = store.records_dir();
        let sync_calls = std::cell::RefCell::new(Vec::new());

        let (quarantined, cleanup_error) = quarantine_bound_file_with(
            &store,
            &path,
            &opened,
            damaged,
            |candidate| -> io::Result<noter_platform::ParentSyncOutcome> {
                let parent = candidate
                    .parent()
                    .expect("recovery candidate has a parent")
                    .to_path_buf();
                sync_calls.borrow_mut().push(parent.clone());
                if parent == source_parent {
                    Err(io::Error::other("injected source parent sync failure"))
                } else {
                    noter_platform::sync_parent(candidate)
                }
            },
        )?;
        drop(opened);

        let cleanup_error = cleanup_error.expect("source parent failure must be surfaced");
        assert_eq!(cleanup_error.kind(), io::ErrorKind::Other);
        assert_eq!(sync_calls.into_inner(), [quarantine_parent, source_parent]);
        assert!(!path.exists());
        assert_eq!(fs::read(&quarantined)?, damaged);
        Ok(())
    }

    #[test]
    fn pathname_and_header_instance_mismatch_is_retained_without_offer() -> io::Result<()> {
        let dir = tempdir()?;
        let store = RecoveryStore::open(dir.path())?;
        let encoded = sample_snapshot(45, b"identity mismatch").encode();
        let mismatched_path = store.record_path(RecoveryInstanceId::new([46; 16]));
        fs::write(&mismatched_path, &encoded)?;

        let scan = store.scan_startup()?;

        assert_eq!(scan.len(), 1);
        assert!(matches!(
            scan[0].disposition(),
            RecoveryScanDisposition::Quarantine(RecoveryQuarantineReason::InstanceMismatch)
        ));
        assert!(scan[0].remains_in_records());
        assert!(scan[0].quarantine_error().is_some());
        assert_eq!(fs::read(&mismatched_path)?, encoded);
        assert!(fs::read_dir(store.quarantine_dir())?.next().is_none());

        let error = store
            .quarantine_file(&mismatched_path)
            .expect_err("public quarantine must reject disagreeing identities");
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert_eq!(fs::read(&mismatched_path)?, encoded);
        assert!(fs::read_dir(store.quarantine_dir())?.next().is_none());
        Ok(())
    }

    #[test]
    fn live_identity_defers_mismatch_notice_without_moving_the_artifact() -> io::Result<()> {
        for live_path_identity in [true, false] {
            let dir = tempdir()?;
            let store = RecoveryStore::open(dir.path())?;
            let path_instance = indexed_instance(47);
            let snapshot = sample_snapshot(48, b"deferred identity mismatch");
            let mismatched_path = store.record_path(path_instance);
            let encoded = snapshot.encode();
            fs::write(&mismatched_path, &encoded)?;
            let live_instance = if live_path_identity {
                path_instance
            } else {
                snapshot.instance_id()
            };
            let lease = store.try_hold_live_lease(live_instance)?;

            assert!(store.scan_startup()?.is_empty());
            assert_eq!(fs::read(&mismatched_path)?, encoded);
            assert!(fs::read_dir(store.quarantine_dir())?.next().is_none());

            store.release_live_lease(lease)?;
            let scan = store.scan_startup()?;
            assert_eq!(scan.len(), 1);
            assert!(matches!(
                scan[0].disposition(),
                RecoveryScanDisposition::Quarantine(RecoveryQuarantineReason::InstanceMismatch)
            ));
            assert_eq!(fs::read(&mismatched_path)?, encoded);
            assert!(fs::read_dir(store.quarantine_dir())?.next().is_none());
        }
        Ok(())
    }

    #[test]
    fn startup_never_quarantines_a_live_instances_damaged_record() -> io::Result<()> {
        let dir = tempdir()?;
        let store = RecoveryStore::open(dir.path())?;
        let snapshot = sample_snapshot(43, b"live damaged record");
        store.persist(&snapshot)?;
        let path = store.record_path(snapshot.instance_id());
        let mut damaged = fs::read(&path)?;
        let last = damaged.len().saturating_sub(1);
        damaged[last] ^= 0x55;
        fs::write(&path, &damaged)?;
        let lease = store.try_hold_live_lease(snapshot.instance_id())?;

        assert!(store.scan_startup()?.is_empty());
        assert_eq!(fs::read(&path)?, damaged);
        assert!(fs::read_dir(store.quarantine_dir())?.next().is_none());
        drop(lease);
        Ok(())
    }

    #[test]
    fn exact_offered_delete_refuses_a_live_foreign_instance() -> io::Result<()> {
        let dir = tempdir()?;
        let store = RecoveryStore::open(dir.path())?;
        let snapshot = sample_snapshot(15, b"live foreign work");
        store.persist(&snapshot)?;
        let scan = store.scan_startup()?;
        let entry = scan.into_entries().pop().expect("one offer");
        let (_, RecoveryScanDisposition::Offer(offer)) = entry.into_parts() else {
            panic!("expected offer");
        };
        let handle = offer.into_cleanup_handles().pop().expect("primary handle");
        let lease = store.try_hold_live_lease(snapshot.instance_id())?;

        let error = store
            .delete_offered_record(handle)
            .expect_err("live foreign record must not be deleted");
        assert_eq!(error.kind(), io::ErrorKind::ResourceBusy);
        assert!(store.record_path(snapshot.instance_id()).exists());
        drop(lease);
        remove_file_if_present(&store, &store.live_path(snapshot.instance_id()))?;
        Ok(())
    }

    #[test]
    fn owned_cleanup_uses_only_canonical_and_keyed_names() -> io::Result<()> {
        let dir = tempdir()?;
        let store = RecoveryStore::open(dir.path())?;
        let snapshot = sample_snapshot(16, b"owned");
        store.persist(&snapshot)?;
        let stage = exclusive_stage_path(
            &store.records_dir(),
            snapshot.instance_id(),
            TemporaryArtifactKind::Stage,
        )?;
        let backup = exclusive_stage_path(
            &store.records_dir(),
            snapshot.instance_id(),
            TemporaryArtifactKind::Backup,
        )?;
        fs::write(&stage, b"not parsed")?;
        fs::write(&backup, b"also not parsed")?;
        let legacy_random = store.records_dir().join(".noter-recovery-legacy.tmp");
        fs::write(&legacy_random, b"unrelated invalid content")?;
        let other = exclusive_stage_path(
            &store.records_dir(),
            RecoveryInstanceId::new([17; 16]),
            TemporaryArtifactKind::Stage,
        )?;
        fs::write(&other, b"foreign invalid content")?;

        store.delete_owned_artifacts(snapshot.instance_id())?;

        assert!(!store.record_path(snapshot.instance_id()).exists());
        assert!(!stage.exists());
        assert!(!backup.exists());
        assert!(legacy_random.exists());
        assert!(other.exists());
        Ok(())
    }

    #[test]
    fn owned_cleanup_bounds_unrelated_directory_work() -> io::Result<()> {
        let dir = tempdir()?;
        let store = RecoveryStore::open(dir.path())?;
        let snapshot = sample_snapshot(18, b"owned bounded cleanup");
        store.persist(&snapshot)?;
        for index in 0..=MAX_OWNED_RECOVERY_CLEANUP_FILES {
            fs::write(
                store
                    .records_dir()
                    .join(format!("unrelated-{index:04}.tmp")),
                b"not recovery content",
            )?;
        }

        let error = store
            .delete_owned_artifacts(snapshot.instance_id())
            .expect_err("surplus entries must surface incomplete cleanup");

        assert_eq!(error.kind(), io::ErrorKind::Other);
        assert!(!store.record_path(snapshot.instance_id()).exists());
        assert!(store.records_dir().join("unrelated-0256.tmp").exists());
        Ok(())
    }

    #[test]
    fn a_held_live_lease_hides_the_instance_from_startup_scan() -> io::Result<()> {
        let dir = tempdir()?;
        let store = RecoveryStore::open(dir.path())?;
        let snapshot = sample_snapshot(9, b"still running");
        store.persist(&snapshot)?;
        let lease = store.try_hold_live_lease(snapshot.instance_id())?;

        assert!(store.instance_is_live(snapshot.instance_id())?);
        assert!(store.scan_startup()?.is_empty());

        drop(lease);
        assert!(!store.instance_is_live(snapshot.instance_id())?);
        let entries = store.scan_startup()?;
        assert_eq!(entries.len(), 1);
        assert_eq!(load_offer(&store, &entries[0])?.content(), b"still running");
        Ok(())
    }

    #[test]
    fn hard_linked_live_markers_fail_closed() -> io::Result<()> {
        let dir = tempdir()?;
        let store = RecoveryStore::open(dir.path())?;
        let instance_id = indexed_instance(26);
        let live_path = store.live_path(instance_id);
        fs::write(&live_path, b"")?;
        let alias = store.root().join("live-marker-alias");
        fs::hard_link(&live_path, &alias)?;

        let acquire = store
            .try_hold_live_lease(instance_id)
            .expect_err("a multiply linked live marker is not private");
        assert_eq!(acquire.kind(), io::ErrorKind::InvalidData);
        let probe = store
            .instance_is_live(instance_id)
            .expect_err("a multiply linked live marker is indeterminate");
        assert_eq!(probe.kind(), io::ErrorKind::InvalidData);
        assert!(live_path.exists());
        assert!(alias.exists());
        Ok(())
    }

    #[test]
    fn releasing_a_live_lease_removes_both_fact_bound_paths() -> io::Result<()> {
        let dir = tempdir()?;
        let store = RecoveryStore::open(dir.path())?;
        let instance_id = indexed_instance(20);
        let lease = store.try_hold_live_lease(instance_id)?;

        assert!(store.live_path(instance_id).exists());
        assert!(store.live_guard_path(instance_id).exists());
        store.release_live_lease(lease)?;

        assert!(!store.live_path(instance_id).exists());
        assert!(!store.live_guard_path(instance_id).exists());
        Ok(())
    }

    #[test]
    fn stale_marker_cleanup_claims_and_removes_both_paths() -> io::Result<()> {
        let dir = tempdir()?;
        let store = RecoveryStore::open(dir.path())?;
        let instance_id = indexed_instance(21);
        fs::write(store.live_path(instance_id), b"")?;
        fs::write(store.live_guard_path(instance_id), b"")?;

        store.cleanup_stale_live_marker(instance_id);

        assert!(!store.live_path(instance_id).exists());
        assert!(!store.live_guard_path(instance_id).exists());
        Ok(())
    }

    #[test]
    fn releasing_an_offered_claim_removes_its_exclusive_lease() -> io::Result<()> {
        let dir = tempdir()?;
        let store = RecoveryStore::open(dir.path())?;
        let snapshot = sample_snapshot(23, b"claim release");
        store.persist(&snapshot)?;
        let scan = store.scan_startup()?;
        let handle = offer(&scan[0]).primary();
        let claim = store.claim_offered_record(handle)?;
        assert!(store.live_path(snapshot.instance_id()).exists());
        assert!(store.live_guard_path(snapshot.instance_id()).exists());

        store.release_claim(claim)?;

        assert!(!store.live_path(snapshot.instance_id()).exists());
        assert!(!store.live_guard_path(snapshot.instance_id()).exists());
        Ok(())
    }

    #[test]
    fn claimed_load_rejects_a_different_instance_handle() -> io::Result<()> {
        let dir = tempdir()?;
        let store = RecoveryStore::open(dir.path())?;
        let first = sample_snapshot(24, b"first claim");
        let second = sample_snapshot(25, b"second claim");
        store.persist(&first)?;
        store.persist(&second)?;
        let scan = store.scan_startup()?;
        let first_handle = scan
            .iter()
            .find_map(|entry| match entry.disposition() {
                RecoveryScanDisposition::Offer(candidate)
                    if candidate.metadata().instance_id() == first.instance_id() =>
                {
                    Some(candidate.primary())
                }
                _ => None,
            })
            .expect("first handle");
        let second_handle = scan
            .iter()
            .find_map(|entry| match entry.disposition() {
                RecoveryScanDisposition::Offer(candidate)
                    if candidate.metadata().instance_id() == second.instance_id() =>
                {
                    Some(candidate.primary())
                }
                _ => None,
            })
            .expect("second handle");
        let claim = store.claim_offered_record(second_handle)?;

        let error = store
            .load_claimed_record(first_handle, &claim)
            .expect_err("a claim must be bound to one recovery instance");
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        store.release_claim(claim)?;
        Ok(())
    }

    #[test]
    fn one_rebound_live_path_cannot_hide_the_independent_guard() -> io::Result<()> {
        let dir = tempdir()?;
        let store = RecoveryStore::open(dir.path())?;
        let snapshot = sample_snapshot(19, b"active guarded recovery");
        store.persist(&snapshot)?;
        let lease = store.try_hold_live_lease(snapshot.instance_id())?;
        let displaced = store.root().join("displaced-live-object");
        fs::rename(store.live_path(snapshot.instance_id()), &displaced)?;

        assert!(store.instance_is_live(snapshot.instance_id())?);
        assert_eq!(
            store
                .try_hold_live_lease(snapshot.instance_id())
                .expect_err("the locked guard must prevent a competing lease")
                .kind(),
            io::ErrorKind::ResourceBusy
        );
        remove_file_if_present(&store, &store.live_path(snapshot.instance_id()))?;
        assert!(
            store
                .scan_startup()?
                .iter()
                .all(|entry| !matches!(entry.disposition(), RecoveryScanDisposition::Offer(_)))
        );

        store.release_live_lease(lease)?;
        assert!(!store.live_path(snapshot.instance_id()).exists());
        assert!(!store.live_guard_path(snapshot.instance_id()).exists());
        // Windows release deletes both lease objects through their handles,
        // including the renamed one.
        match fs::remove_file(&displaced) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        Ok(())
    }

    #[test]
    fn unix_live_cleanup_accepts_an_already_unlinked_path() -> io::Result<()> {
        let dir = tempdir()?;
        let store = RecoveryStore::open(dir.path())?;
        let path = store.records_dir().join("claimed.live");
        let locked = acquire_live_file(&store, &path)?;
        fs::remove_file(&path)?;

        delete_claimed_live_path_unix_fallback(&store, &path, &locked.file, locked.facts)?;

        assert!(!path.exists());
        Ok(())
    }

    #[test]
    fn corrupt_records_are_quarantined_on_scan() -> io::Result<()> {
        let dir = tempdir()?;
        let store = RecoveryStore::open(dir.path())?;
        let path = store.records_dir().join("broken.rec");
        fs::write(&path, b"not a recovery record")?;

        let entries = store.scan_startup()?;
        assert_eq!(entries.len(), 1);
        assert!(matches!(
            entries[0].disposition(),
            RecoveryScanDisposition::Quarantine(
                RecoveryQuarantineReason::Truncated | RecoveryQuarantineReason::InvalidMagic
            )
        ));
        assert!(!path.exists());
        assert!(!entries[0].remains_in_records());
        assert!(entries[0].quarantine_error().is_none());
        let quarantined = fs::read_dir(store.quarantine_dir())?
            .next()
            .transpose()?
            .expect("quarantined exact bytes");
        assert_eq!(fs::read(quarantined.path())?, b"not a recovery record");
        Ok(())
    }

    #[test]
    fn missing_quarantine_source_is_not_success() -> io::Result<()> {
        let dir = tempdir()?;
        let store = RecoveryStore::open(dir.path())?;
        let missing = store.records_dir().join("gone.rec");
        let error = store
            .quarantine_file(&missing)
            .expect_err("missing source must fail");
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        Ok(())
    }

    #[test]
    fn missing_candidate_is_omitted_from_scan_but_public_quarantine_fails() -> io::Result<()> {
        let directory = tempdir()?;
        let store = RecoveryStore::open(directory.path())?;
        let missing = store.records_dir().join("disappeared.rec");

        assert!(matches!(
            open_recovery_candidate(&store, &missing),
            Err(OpenRecoveryCandidateFailure::Missing)
        ));
        assert!(store.scan_startup()?.is_empty());
        assert_eq!(
            store
                .quarantine_file(&missing)
                .expect_err("explicit quarantine must not accept a missing source")
                .kind(),
            io::ErrorKind::NotFound
        );
        Ok(())
    }

    #[test]
    fn inaccessible_candidate_preserves_the_original_io_error() {
        let code = if cfg!(windows) { 5 } else { 13 };
        let failure = classify_recovery_candidate_io(io::Error::from_raw_os_error(code));

        let OpenRecoveryCandidateFailure::Inaccessible(error) = failure else {
            panic!("a non-missing access failure must remain inaccessible");
        };
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(error.raw_os_error(), Some(code));
    }

    #[test]
    fn startup_metadata_ignores_only_missing_and_preserves_other_io_errors() {
        assert_eq!(classify_startup_entry(Ok(true)).unwrap(), Some(true));
        assert_eq!(classify_startup_entry(Ok(false)).unwrap(), Some(false));
        let missing = classify_startup_entry(Err(io::Error::new(
            io::ErrorKind::NotFound,
            "injected disappearance",
        )))
        .expect("a metadata disappearance is an ordinary scan race");
        assert!(missing.is_none());

        let code = if cfg!(windows) { 5 } else { 13 };
        let error = classify_startup_entry(Err(io::Error::from_raw_os_error(code)))
            .expect_err("an inaccessible enumerated candidate must fail the scan closed");
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(error.raw_os_error(), Some(code));
    }

    #[test]
    fn public_quarantine_reports_a_retained_source_as_failure() {
        let destination = PathBuf::from("verified-quarantine-copy.rec");
        let cleanup_error = io::Error::new(
            io::ErrorKind::PermissionDenied,
            "bound source could not be removed",
        );
        let error = finish_public_quarantine(Ok((destination, Some(cleanup_error))), Ok(()))
            .expect_err("a retained source is not a completed move");
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
    }

    #[test]
    fn checksum_tamper_is_quarantined() -> io::Result<()> {
        let dir = tempdir()?;
        let store = RecoveryStore::open(dir.path())?;
        let snapshot = sample_snapshot(2, b"safe");
        store.persist(&snapshot)?;
        let path = store.record_path(snapshot.instance_id());
        let mut bytes = fs::read(&path)?;
        let last = bytes.len() - 1;
        bytes[last] ^= 0x5A;
        fs::write(&path, bytes)?;

        let entries = store.scan_startup()?;
        assert_eq!(entries.len(), 1);
        assert!(matches!(
            entries[0].disposition(),
            RecoveryScanDisposition::Quarantine(RecoveryQuarantineReason::ChecksumMismatch)
        ));
        assert!(!path.exists());
        Ok(())
    }

    #[test]
    fn unknown_schema_is_quarantined() -> io::Result<()> {
        let dir = tempdir()?;
        let store = RecoveryStore::open(dir.path())?;
        let snapshot = sample_snapshot(3, b"schema");
        store.persist(&snapshot)?;
        let path = store.record_path(snapshot.instance_id());
        let mut bytes = fs::read(&path)?;
        bytes[8..12].copy_from_slice(&(RECOVERY_SCHEMA_VERSION + 1).to_le_bytes());
        fs::write(&path, bytes)?;

        let entries = store.scan_startup()?;
        assert!(matches!(
            entries[0].disposition(),
            RecoveryScanDisposition::Quarantine(RecoveryQuarantineReason::UnknownSchema)
        ));
        Ok(())
    }

    #[test]
    fn resource_ceilings_are_exact() {
        assert_eq!(MAX_STARTUP_RECOVERY_OFFERS, 32);
        assert_eq!(MAX_STARTUP_RECOVERY_FILES, 256);
        assert_eq!(MAX_STARTUP_RECOVERY_DIRECTORY_ENTRIES, 1024);
        assert_eq!(MAX_STARTUP_QUARANTINE_RESULTS, 32);
        assert_eq!(MAX_SUPERSEDED_RECOVERY_HANDLES, 16);
        assert_eq!(MAX_STARTUP_RECOVERY_BYTES, 128 * 1024 * 1024);
        assert_eq!(MAX_RECOVERY_FILE_BYTES, 64 * 1024 * 1024 + 256 * 1024);
        assert_eq!(MAX_RECOVERY_FILE_BYTES, 67_371_008);
        assert_eq!(
            advance_scan_byte_budget(MAX_STARTUP_RECOVERY_BYTES - 1, 1),
            Some(MAX_STARTUP_RECOVERY_BYTES)
        );
        assert_eq!(
            advance_scan_byte_budget(MAX_STARTUP_RECOVERY_BYTES, 1),
            None
        );
    }

    #[test]
    fn live_records_do_not_consume_the_eligible_candidate_budget() -> io::Result<()> {
        let dir = tempdir()?;
        let store = RecoveryStore::open(dir.path())?;
        let mut leases = Vec::with_capacity(MAX_STARTUP_RECOVERY_FILES);
        for index in 1..=MAX_STARTUP_RECOVERY_FILES {
            let instance_id = indexed_instance(index);
            let snapshot = RecoverySnapshot::try_new(RecoverySnapshotParts {
                document_id: RecoveryDocumentId::new(instance_id.as_bytes()),
                instance_id,
                revision: Revision::new(1),
                created_at: RecoveryWallTime::from_unix_millis(1),
                updated_at: RecoveryWallTime::from_unix_millis(2),
                original_path: Vec::new(),
                bom: Bom::Absent,
                encoding: Encoding::Utf8,
                selection: Selection::caret(0),
                content: b"live noise".to_vec(),
            })
            .expect("live snapshot");
            store.persist(&snapshot)?;
            leases.push(store.try_hold_live_lease(instance_id)?);
        }
        let dead = sample_snapshot(0, b"dead canonical recovery");
        store.persist(&dead)?;

        let scan = store.scan_startup()?;
        assert_eq!(scan.len(), 1);
        assert_eq!(offer(&scan[0]).metadata().instance_id(), dead.instance_id());
        drop(leases);
        Ok(())
    }

    #[test]
    fn repeated_bounded_scans_progress_past_stale_live_noise() -> io::Result<()> {
        let dir = tempdir()?;
        let store = RecoveryStore::open(dir.path())?;
        for index in 1..=MAX_STARTUP_RECOVERY_DIRECTORY_ENTRIES + 1 {
            fs::write(store.live_path(indexed_instance(index)), b"")?;
        }
        let dead = sample_snapshot(0, b"recovery behind stale live noise");
        store.persist(&dead)?;

        let first = store.scan_startup()?;
        let found_first = first.iter().any(|entry| {
            matches!(entry.disposition(), RecoveryScanDisposition::Offer(candidate) if candidate.metadata().instance_id() == dead.instance_id())
        });
        if !found_first {
            assert!(first.directory_limit_reached());
            let second = store.scan_startup()?;
            assert!(second.iter().any(|entry| {
                matches!(entry.disposition(), RecoveryScanDisposition::Offer(candidate) if candidate.metadata().instance_id() == dead.instance_id())
            }));
        }
        Ok(())
    }

    #[test]
    fn startup_directory_limit_counts_non_file_entries() -> io::Result<()> {
        let dir = tempdir()?;
        let store = RecoveryStore::open(dir.path())?;
        for index in 0..=MAX_STARTUP_RECOVERY_DIRECTORY_ENTRIES {
            fs::create_dir(store.records_dir().join(format!("directory-{index:04}")))?;
        }

        let scan = store.scan_startup()?;

        assert!(scan.is_empty());
        assert!(scan.directory_limit_reached());
        assert!(scan.has_omissions());
        Ok(())
    }

    #[test]
    fn startup_scan_skips_directories_without_quarantining_them() -> io::Result<()> {
        let dir = tempdir()?;
        let store = RecoveryStore::open(dir.path())?;
        let directory = store.records_dir().join("folder.rec");
        fs::create_dir(&directory)?;

        assert!(!store.entry_is_file(&directory)?);
        assert_eq!(startup_entry_is_file(&store, &directory)?, Some(false));
        let scan = store.scan_startup()?;
        assert!(scan.is_empty());
        assert!(directory.is_dir());
        assert!(store.quarantine_dir().read_dir()?.next().is_none());
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn startup_scan_retains_an_unsafe_windows_name_without_hiding_valid_offers() -> io::Result<()> {
        let dir = tempdir()?;
        let store = RecoveryStore::open(dir.path())?;
        let snapshot = sample_snapshot(3, b"recoverable text");
        store.persist(&snapshot)?;

        let unsafe_path = store.records_dir().join("unsafe.漢.");
        let verbatim = PathBuf::from(format!(r"\\?\{}", unsafe_path.display()));
        fs::write(&verbatim, b"untrusted neighbor")?;
        let scan = store.scan_startup();
        assert_eq!(fs::read(&verbatim)?, b"untrusted neighbor");
        fs::remove_file(&verbatim)?;
        let scan = scan?;

        assert!(scan.iter().any(|entry| matches!(
            entry.disposition(),
            RecoveryScanDisposition::Offer(offer)
                if offer.metadata().instance_id() == snapshot.instance_id()
        )));
        assert!(scan.iter().any(|entry| {
            matches!(
                entry.disposition(),
                RecoveryScanDisposition::Quarantine(RecoveryQuarantineReason::UnsafeName)
            ) && entry.path() == unsafe_path
                && entry
                    .quarantine_error()
                    .is_some_and(|message| !message.contains("unsafe.漢."))
        }));
        Ok(())
    }

    #[test]
    fn recovery_entry_operations_reject_paths_outside_bound_directories() -> io::Result<()> {
        let dir = tempdir()?;
        let store = RecoveryStore::open(dir.path())?;
        let outside = dir.path().join("outside.rec");
        fs::write(&outside, b"outside recovery")?;
        let expected = noter_platform::open_existing_no_follow(&outside)?;

        assert_eq!(
            store.entry_paths(dir.path(), 1).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(
            store.entry_open_existing(&outside).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(
            store.entry_open_for_cleanup(&outside).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(
            store.entry_create_private_new(&outside).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(
            store.entry_is_file(&outside).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(
            store.entry_remove(&outside).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(
            store
                .entry_remove_if_identifies(&outside, &expected)
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(
            store.sync_entry_directory(&outside).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
        #[cfg(not(unix))]
        assert_eq!(
            store
                .windows_remove_if_named_identity(
                    &outside,
                    noter_platform::file_facts(&expected)?.identity()
                )
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(fs::read(&outside)?, b"outside recovery");
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn recovery_entry_directory_sync_uses_both_held_directories() -> io::Result<()> {
        let dir = tempdir()?;
        let store = RecoveryStore::open(dir.path())?;
        for directory in [store.records_dir(), store.quarantine_dir()] {
            let entry = directory.join("barrier.rec");
            let mut file = store.entry_create_private_new(&entry)?;
            file.write_all(b"barrier")?;
            noter_platform::sync_file(&file)?;
            assert_eq!(
                store.sync_entry_directory(&entry)?,
                noter_platform::ParentSyncOutcome::Synced
            );
        }
        Ok(())
    }

    #[test]
    fn identity_checked_entry_removal_rejects_a_different_file() -> io::Result<()> {
        let dir = tempdir()?;
        let store = RecoveryStore::open(dir.path())?;
        let expected_path = store.records_dir().join("expected.rec");
        let named_path = store.records_dir().join("named.rec");
        fs::write(&expected_path, b"expected")?;
        fs::write(&named_path, b"named")?;
        let expected = store.entry_open_for_cleanup(&expected_path)?;

        assert_eq!(
            store
                .entry_remove_if_identifies(&named_path, &expected)
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidData
        );
        #[cfg(not(unix))]
        assert_eq!(
            store
                .windows_remove_if_named_identity(
                    &named_path,
                    noter_platform::file_facts(&expected)?.identity()
                )
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidData
        );
        assert_eq!(fs::read(&named_path)?, b"named");
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn identity_checked_removal_never_deletes_a_rebound_name() -> io::Result<()> {
        let dir = tempdir()?;
        let store = RecoveryStore::open(dir.path())?;
        let named_path = store.records_dir().join("named.rec");
        let moved_path = store.records_dir().join("moved.rec");
        fs::write(&named_path, b"original")?;
        let expected = noter_platform::file_facts(&File::open(&named_path)?)?.identity();

        let opened = store.entry_open_for_cleanup(&named_path)?;
        windows_remove_if_named_with(&opened, expected, || {
            fs::rename(&named_path, &moved_path)?;
            fs::write(&named_path, b"replacement")
        })?;
        drop(opened);

        assert_eq!(fs::read(&named_path)?, b"replacement");
        assert!(!moved_path.exists());
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn bound_entry_opens_accept_an_alternate_state_path_spelling() -> io::Result<()> {
        let dir = tempdir()?;
        let state = dir.path().join("state");
        let alternate = PathBuf::from(state.to_string_lossy().replace('\\', "/"));
        let store = RecoveryStore::open_in_state(alternate)?;
        let path = store.records_dir().join("entry.rec");
        fs::write(&path, b"bound entry")?;
        let mut opened = store.entry_open_existing(&path)?;
        let mut bytes = Vec::new();
        opened.read_to_end(&mut bytes)?;
        assert_eq!(bytes, b"bound entry");
        Ok(())
    }

    #[test]
    fn startup_file_and_quarantine_result_bounds_are_surfaced() -> io::Result<()> {
        let dir = tempdir()?;
        let store = RecoveryStore::open(dir.path())?;
        for index in 0..=MAX_STARTUP_RECOVERY_FILES {
            fs::write(
                store.records_dir().join(format!("broken-{index:04}.rec")),
                b"broken",
            )?;
        }

        let scan = store.scan_startup()?;

        assert!(scan.limit_reached());
        assert!(scan.has_omissions());
        assert_eq!(scan.len(), MAX_STARTUP_QUARANTINE_RESULTS);
        assert_eq!(
            scan.quarantine_results_omitted(),
            MAX_STARTUP_RECOVERY_FILES - MAX_STARTUP_QUARANTINE_RESULTS
        );
        assert_eq!(fs::read_dir(store.records_dir())?.count(), 1);
        Ok(())
    }

    #[test]
    fn superseded_handle_bound_is_surfaced_and_primary_is_cleanup_last() -> io::Result<()> {
        let dir = tempdir()?;
        let store = RecoveryStore::open(dir.path())?;
        let instance = 18;
        for revision in 0..=MAX_SUPERSEDED_RECOVERY_HANDLES + 1 {
            let snapshot = snapshot_at(
                instance,
                u64::try_from(revision).expect("fixture revision"),
                1,
                format!("revision-{revision}").as_bytes(),
            );
            let path = if revision == MAX_SUPERSEDED_RECOVERY_HANDLES + 1 {
                store.record_path(snapshot.instance_id())
            } else {
                store
                    .records_dir()
                    .join(format!("duplicate-{revision:02}.tmp"))
            };
            fs::write(path, snapshot.encode())?;
        }

        let scan = store.scan_startup()?;
        assert!(scan.superseded_handles_omitted());
        assert!(scan.has_omissions());
        let entry = scan.into_entries().pop().expect("one offer");
        let (_, RecoveryScanDisposition::Offer(offer)) = entry.into_parts() else {
            panic!("expected offer");
        };
        assert_eq!(offer.superseded().len(), MAX_SUPERSEDED_RECOVERY_HANDLES);
        let handles = offer.into_cleanup_handles();
        assert_eq!(
            handles.last().expect("primary last").metadata().revision(),
            Revision::new(
                u64::try_from(MAX_SUPERSEDED_RECOVERY_HANDLES + 1).expect("fixture revision")
            )
        );
        Ok(())
    }

    #[test]
    fn delete_record_rejects_non_missing_failures() -> io::Result<()> {
        let dir = tempdir()?;
        let store = RecoveryStore::open(dir.path())?;
        let id = RecoveryInstanceId::new([42; 16]);
        let path = store.record_path(id);
        fs::create_dir(&path)?;
        let error = store
            .delete_record(id)
            .expect_err("directory at record path is not a successful missing delete");
        assert_ne!(error.kind(), io::ErrorKind::NotFound);
        assert!(path.exists());
        Ok(())
    }

    #[test]
    fn live_probe_errors_fail_closed() -> io::Result<()> {
        let dir = tempdir()?;
        let store = RecoveryStore::open(dir.path())?;
        let snapshot = sample_snapshot(43, b"protected recovery");
        store.persist(&snapshot)?;
        fs::create_dir(store.live_path(snapshot.instance_id()))?;

        assert!(store.instance_is_live(snapshot.instance_id()).is_err());
        assert!(store.scan_startup().is_err());
        assert!(store.record_path(snapshot.instance_id()).exists());
        Ok(())
    }

    #[test]
    fn record_cleanup_preserves_the_live_lease() -> io::Result<()> {
        let dir = tempdir()?;
        let store = RecoveryStore::open(dir.path())?;
        let snapshot = sample_snapshot(44, b"clean now");
        store.persist(&snapshot)?;
        let lease = store.try_hold_live_lease(snapshot.instance_id())?;

        store.delete_record(snapshot.instance_id())?;

        assert!(!store.record_path(snapshot.instance_id()).exists());
        assert!(store.live_path(snapshot.instance_id()).exists());
        assert!(store.instance_is_live(snapshot.instance_id())?);
        drop(lease);
        Ok(())
    }

    #[test]
    fn oversized_recovery_file_is_quarantined() -> io::Result<()> {
        let dir = tempdir()?;
        let store = RecoveryStore::open(dir.path())?;
        let path = store.records_dir().join("huge.rec");
        // Metadata length check happens before a full read; use set_len so the
        // ceiling is exercised without writing 64 MiB of payload bytes.
        let file = File::create(&path)?;
        file.set_len(MAX_RECOVERY_FILE_BYTES + 1)?;
        drop(file);

        let entries = store.scan_startup()?;
        assert_eq!(entries.len(), 1);
        assert!(matches!(
            entries[0].disposition(),
            RecoveryScanDisposition::Quarantine(RecoveryQuarantineReason::ContentTooLarge)
        ));
        Ok(())
    }

    #[test]
    fn exact_recovery_file_ceiling_is_not_size_rejected() -> io::Result<()> {
        // metadata.len() > MAX must stay strict greater-than: exact size proceeds
        // to content validation (truncated/magic) instead of ContentTooLarge.
        let dir = tempdir()?;
        let store = RecoveryStore::open(dir.path())?;
        let path = store.records_dir().join("exact-ceiling.rec");
        let file = File::create(&path)?;
        file.set_len(MAX_RECOVERY_FILE_BYTES)?;
        drop(file);

        let entries = store.scan_startup()?;
        assert_eq!(entries.len(), 1);
        assert!(
            !matches!(
                entries[0].disposition(),
                RecoveryScanDisposition::Quarantine(RecoveryQuarantineReason::ContentTooLarge)
            ),
            "exact file ceiling must not be size-rejected, got {:?}",
            entries[0].disposition()
        );
        Ok(())
    }

    #[cfg(not(windows))]
    #[test]
    fn missing_records_directory_scans_as_empty() -> io::Result<()> {
        let dir = tempdir()?;
        let store = RecoveryStore::open(dir.path())?;
        fs::remove_dir_all(store.records_dir())?;
        let entries = store.scan_startup()?;
        assert!(
            entries.is_empty(),
            "a missing records directory is an empty startup scan, not an error"
        );
        store.delete_owned_artifacts(indexed_instance(27))?;
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn startup_scan_leaves_links_in_the_records_directory_alone() -> io::Result<()> {
        let dir = tempdir()?;
        let store = RecoveryStore::open(dir.path())?;
        let target = dir.path().join("elsewhere.rec");
        fs::write(&target, b"not a recovery record")?;
        let link = store.records_dir().join("linked.rec");
        std::os::unix::fs::symlink(&target, &link)?;

        assert!(store.scan_startup()?.is_empty());
        assert!(fs::symlink_metadata(&link)?.file_type().is_symlink());
        assert!(store.quarantine_dir().read_dir()?.next().is_none());
        assert_eq!(fs::read(&target)?, b"not a recovery record");
        Ok(())
    }

    #[test]
    fn a_just_created_entry_is_discarded_by_identity() -> io::Result<()> {
        let dir = tempdir()?;
        let store = RecoveryStore::open(dir.path())?;
        let path = store.quarantine_dir().join("partial.rec");
        let file = store.entry_create_private_new(&path)?;

        discard_created_entry(&store, &path, file);
        assert!(!path.exists());
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn a_replaced_records_path_cannot_redirect_recovery_work() -> io::Result<()> {
        let dir = tempdir()?;
        let store = RecoveryStore::open(dir.path())?;
        let records = store.records_dir();
        fs::remove_dir_all(&records)?;
        fs::write(&records, b"not a directory")?;

        store.delete_owned_artifacts(indexed_instance(28))?;
        assert!(store.scan_startup()?.is_empty());
        let error = store
            .persist(&sample_snapshot(28, b"after removal"))
            .expect_err("a removed records directory must fail persistence visibly");
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        assert_eq!(fs::read(&records)?, b"not a directory");
        Ok(())
    }

    #[cfg(not(windows))]
    #[test]
    fn quarantine_error_is_reported_when_move_fails() -> io::Result<()> {
        // A valid quarantine failure leaves remains_in_records true and a message.
        // Use a non-empty records file, then remove write access to quarantine by
        // replacing the quarantine directory with a file so rename fails.
        let dir = tempdir()?;
        let store = RecoveryStore::open(dir.path())?;
        let path = store.records_dir().join("broken.rec");
        fs::write(&path, b"not a recovery record")?;
        let quarantine = store.quarantine_dir();
        fs::remove_dir_all(&quarantine)?;
        fs::write(&quarantine, b"block")?;

        let entries = store.scan_startup()?;
        assert_eq!(entries.len(), 1);
        assert!(entries[0].remains_in_records());
        assert!(entries[0].quarantine_error().is_some());
        assert!(path.exists());
        Ok(())
    }

    #[test]
    fn surplus_valid_records_remain_for_later_session() -> io::Result<()> {
        let dir = tempdir()?;
        let store = RecoveryStore::open(dir.path())?;
        for index in 0..=MAX_STARTUP_RECOVERY_OFFERS {
            let instance = u8::try_from(index).unwrap_or(u8::MAX);
            // Distinct instance ids: use patterned bytes.
            let mut id = [0_u8; 16];
            id[0] = instance;
            id[1] = (index / 256) as u8;
            let snapshot = RecoverySnapshot::try_new(RecoverySnapshotParts {
                document_id: RecoveryDocumentId::new(id),
                instance_id: RecoveryInstanceId::new(id),
                revision: Revision::new(1),
                created_at: RecoveryWallTime::from_unix_millis(1),
                updated_at: RecoveryWallTime::from_unix_millis(2),
                original_path: Vec::new(),
                bom: Bom::Absent,
                encoding: Encoding::Utf8,
                selection: Selection::caret(0),
                content: format!("doc-{index}").into_bytes(),
            })
            .expect("snapshot");
            store.persist(&snapshot)?;
        }

        let entries = store.scan_startup()?;
        let offers = entries
            .iter()
            .filter(|entry| matches!(entry.disposition(), RecoveryScanDisposition::Offer(_)))
            .count();
        assert_eq!(offers, MAX_STARTUP_RECOVERY_OFFERS);
        assert!(entries.offers_omitted());

        let remaining = fs::read_dir(store.records_dir())?
            .filter_map(Result::ok)
            .filter(|entry| entry.path().is_file())
            .count();
        assert_eq!(remaining, MAX_STARTUP_RECOVERY_OFFERS + 1);
        Ok(())
    }

    #[test]
    fn byte_budget_skips_oversized_record_and_still_offers_smaller_records() -> io::Result<()> {
        let dir = tempdir()?;
        let store = RecoveryStore::open(dir.path())?;
        // Write two maximum-size (64 MiB) records sorted ahead of two small (1 KiB)
        // records. The first 64 MiB record fits inside the 128 MiB budget; the
        // second exceeds it and must be skipped (`continue`), allowing the two
        // small records sorted after it to still be offered (3 offers total).
        let specs: [([u8; 16], usize); 4] = [
            ([0x01; 16], 64 * 1024 * 1024),
            ([0x02; 16], 64 * 1024 * 1024),
            ([0x03; 16], 1024),
            ([0x04; 16], 1024),
        ];
        for (id, len) in specs {
            let snapshot = RecoverySnapshot::try_new(RecoverySnapshotParts {
                document_id: RecoveryDocumentId::new(id),
                instance_id: RecoveryInstanceId::new(id),
                revision: Revision::new(1),
                created_at: RecoveryWallTime::from_unix_millis(1),
                updated_at: RecoveryWallTime::from_unix_millis(2),
                original_path: Vec::new(),
                bom: Bom::Absent,
                encoding: Encoding::Utf8,
                selection: Selection::caret(0),
                content: vec![b'x'; len],
            })
            .expect("snapshot");
            store.persist(&snapshot)?;
        }

        let scan = store.scan_startup()?;
        let offers = scan
            .iter()
            .filter(|entry| matches!(entry.disposition(), RecoveryScanDisposition::Offer(_)))
            .count();
        assert!(scan.byte_limit_reached());
        assert_eq!(offers, 3);
        Ok(())
    }
}
