//! Revision-tagged, fault-injectable save protocol.

use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use thiserror::Error;

use super::revision::Revision;
pub use crate::core::fs_storage::{
    MAX_RETAINED_SAVE_SIBLINGS, list_retained_save_siblings,
    list_retained_save_siblings_for_destination,
};

/// Strength of the platform-provided file identifier.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum IdentityQuality {
    /// The preferred native identifier for the current platform.
    Preferred,
    /// A reduced identifier used when the preferred query is unavailable.
    Reduced,
}

/// A stable platform file identity represented as volume and file components.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct FileIdentity {
    quality: IdentityQuality,
    volume: u128,
    file: u128,
}

impl FileIdentity {
    /// Creates a platform-neutral identity from adapter-provided components.
    pub const fn new(volume: u128, file: u128) -> Self {
        Self {
            quality: IdentityQuality::Preferred,
            volume,
            file,
        }
    }

    /// Creates a reduced-strength identity from fallback platform components.
    pub const fn reduced(volume: u128, file: u128) -> Self {
        Self {
            quality: IdentityQuality::Reduced,
            volume,
            file,
        }
    }

    /// Returns the platform identity strength.
    pub const fn quality(self) -> IdentityQuality {
        self.quality
    }

    /// Returns the volume or device component.
    pub const fn volume(self) -> u128 {
        self.volume
    }

    /// Returns the file or inode component.
    pub const fn file(self) -> u128 {
        self.file
    }
}

/// One retained save sibling whose identity was verified through an open handle.
///
/// The path is the directory entry observed at verification time. Removal must
/// open that path again and refuse unless the same single-link identity is
/// still there. The value does not authorize deletion by name or pattern.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct RetainedSaveSibling {
    path: PathBuf,
    identity: FileIdentity,
}

impl RetainedSaveSibling {
    /// Records a sibling path and the identity read from its open handle.
    pub const fn new(path: PathBuf, identity: FileIdentity) -> Self {
        Self { path, identity }
    }

    /// Returns the directory entry that named the sibling when it was verified.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Returns the identity captured from the open sibling.
    pub const fn identity(&self) -> FileIdentity {
        self.identity
    }
}

/// A BLAKE3-256 digest of serialized file content.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct ContentFingerprint([u8; 32]);

impl ContentFingerprint {
    /// Creates a fingerprint from an already validated BLAKE3-256 digest.
    pub const fn new(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// Computes the fingerprint of a complete byte slice.
    pub fn from_bytes(bytes: &[u8]) -> Self {
        Self(*blake3::hash(bytes).as_bytes())
    }

    /// Computes the fingerprint of all bytes read from a stream.
    ///
    /// # Errors
    ///
    /// Returns the reader's error if the complete stream cannot be consumed.
    pub fn from_reader(reader: impl Read) -> io::Result<Self> {
        let mut hasher = blake3::Hasher::new();
        hasher.update_reader(reader)?;
        Ok(Self(*hasher.finalize().as_bytes()))
    }

    /// Returns the digest bytes.
    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

/// Opaque platform components for the last content or metadata change.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct FileChangeToken {
    primary: i64,
    secondary: i64,
}

impl FileChangeToken {
    /// Creates a token from platform-provided timestamp components.
    pub const fn new(primary: i64, secondary: i64) -> Self {
        Self { primary, secondary }
    }

    /// Returns the primary platform timestamp component.
    pub const fn primary(self) -> i64 {
        self.primary
    }

    /// Returns the platform's secondary change component.
    pub const fn secondary(self) -> i64 {
        self.secondary
    }
}

/// Identity and content facts captured for an existing regular file.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct FileObservation {
    identity: FileIdentity,
    fingerprint: ContentFingerprint,
    length: u64,
    link_count: u64,
    change_token: FileChangeToken,
}

impl FileObservation {
    /// Creates a complete regular-file observation.
    pub const fn new(
        identity: FileIdentity,
        fingerprint: ContentFingerprint,
        length: u64,
        link_count: u64,
        change_token: FileChangeToken,
    ) -> Self {
        Self {
            identity,
            fingerprint,
            length,
            link_count,
            change_token,
        }
    }

    /// Returns the platform file identity.
    pub const fn identity(self) -> FileIdentity {
        self.identity
    }

    /// Returns the serialized-content fingerprint.
    pub const fn fingerprint(self) -> ContentFingerprint {
        self.fingerprint
    }

    /// Returns the observed byte length.
    pub const fn length(self) -> u64 {
        self.length
    }

    /// Returns the observed hard-link count.
    pub const fn link_count(self) -> u64 {
        self.link_count
    }

    /// Returns the platform content-or-metadata change timestamp.
    pub const fn change_token(self) -> FileChangeToken {
        self.change_token
    }
}

/// A non-regular final path entry that cannot be overwritten implicitly.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SpecialFileKind {
    /// A symbolic link or Windows reparse point.
    SymbolicLink,
    /// A directory.
    Directory,
    /// A device, socket, pipe, or other unsupported object.
    Other,
}

/// The observed state of a save destination.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TargetState {
    /// No final path entry exists.
    Missing,
    /// A supported regular file exists.
    Regular(FileObservation),
    /// A final path entry exists but is not safe for implicit replacement.
    Special(SpecialFileKind),
}

/// The destination state against which a snapshot may commit.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TargetExpectation {
    /// The destination must remain absent through commit.
    Missing,
    /// The destination must remain this exact file version through commit.
    Existing(FileObservation),
}

impl TargetExpectation {
    /// Returns whether a freshly observed destination still matches this expectation.
    pub fn matches_state(self, state: TargetState) -> bool {
        matches!(
            (self, state),
            (Self::Missing, TargetState::Missing) | (Self::Existing(_), TargetState::Regular(_))
        ) && match (self, state) {
            (Self::Existing(expected), TargetState::Regular(actual)) => expected == actual,
            _ => true,
        }
    }

    fn matches(self, state: TargetState) -> bool {
        self.matches_state(state)
    }
}

/// Immutable bytes and destination facts captured for one document revision.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SaveSnapshot {
    revision: Revision,
    target: PathBuf,
    expected: TargetExpectation,
    bytes: Arc<[u8]>,
}

impl SaveSnapshot {
    /// Creates an immutable save snapshot.
    pub fn new(
        revision: Revision,
        target: PathBuf,
        expected: TargetExpectation,
        bytes: impl Into<Arc<[u8]>>,
    ) -> Self {
        Self {
            revision,
            target,
            expected,
            bytes: bytes.into(),
        }
    }

    /// Returns the document revision represented by this snapshot.
    pub const fn revision(&self) -> Revision {
        self.revision
    }

    /// Returns the final destination path.
    pub fn target(&self) -> &Path {
        &self.target
    }

    /// Returns the destination state required for commit.
    pub const fn expected(&self) -> TargetExpectation {
        self.expected
    }

    /// Returns the exact serialized bytes to commit.
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}

/// A fault boundary in the save protocol.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SaveStage {
    /// Initial destination inspection.
    InspectInitial,
    /// Unique sibling creation.
    CreateTemporary,
    /// Temporary-file content write.
    Write,
    /// User-space buffer flush.
    Flush,
    /// Destination metadata application.
    ApplyMetadata,
    /// Temporary-file data and metadata synchronization.
    SyncFile,
    /// Immediate pre-commit destination revalidation.
    Revalidate,
    /// Atomic replacement or exclusive creation.
    Replace,
    /// Post-commit destination-state reconciliation.
    Reconcile,
    /// Parent-directory or platform-equivalent synchronization.
    SyncParent,
    /// Temporary or backup artifact cleanup.
    Cleanup,
}

/// A storage failure tagged with the exact protocol boundary.
#[derive(Clone, PartialEq, Eq, Error, Debug)]
#[error("{stage:?} failed: {message}")]
pub struct StorageError {
    stage: SaveStage,
    message: String,
}

impl StorageError {
    /// Creates a tagged storage failure.
    pub fn new(stage: SaveStage, message: impl Into<String>) -> Self {
        Self {
            stage,
            message: message.into(),
        }
    }

    /// Returns the failed protocol boundary.
    pub const fn stage(&self) -> SaveStage {
        self.stage
    }

    /// Returns the non-sensitive diagnostic message.
    pub fn message(&self) -> &str {
        &self.message
    }
}

/// A private-sibling creation failure and any independently actionable cleanup
/// failure that occurred after the sibling was created.
///
/// Creation normally fails before a temporary object exists. A native identity
/// query or platform security finalization can instead fail immediately after
/// exclusive creation. In those narrow cases the adapter must report both the
/// primary failure and whether the newly created sibling could not be removed
/// safely.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct TemporaryCreationFailure {
    error: StorageError,
    cleanup_error: Option<StorageError>,
}

impl TemporaryCreationFailure {
    /// Creates a failure with an optional retained-artifact warning.
    pub const fn new(error: StorageError, cleanup_error: Option<StorageError>) -> Self {
        Self {
            error,
            cleanup_error,
        }
    }

    /// Returns the primary creation failure.
    pub const fn error(&self) -> &StorageError {
        &self.error
    }

    /// Returns the retained-artifact warning, when cleanup also failed.
    pub const fn cleanup_error(&self) -> Option<&StorageError> {
        self.cleanup_error.as_ref()
    }

    fn into_parts(self) -> (StorageError, Option<StorageError>) {
        (self.error, self.cleanup_error)
    }
}

impl From<StorageError> for TemporaryCreationFailure {
    fn from(error: StorageError) -> Self {
        Self::new(error, None)
    }
}

/// Verified destination facts and commit cleanup status after replacement.
#[must_use = "a committed replacement receipt carries its one-shot parent barrier"]
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ReplaceReceipt<P = ()> {
    observation: FileObservation,
    cleanup_warnings: Vec<StorageError>,
    durability_warnings: Vec<StorageError>,
    retained_siblings: Vec<RetainedSaveSibling>,
    parent_sync: P,
}

impl ReplaceReceipt<()> {
    /// Creates a verified replacement receipt without a cleanup warning.
    pub const fn new(observation: FileObservation) -> Self {
        Self {
            observation,
            cleanup_warnings: Vec::new(),
            durability_warnings: Vec::new(),
            retained_siblings: Vec::new(),
            parent_sync: (),
        }
    }

    /// Creates a verified replacement receipt with a post-commit cleanup warning.
    pub fn with_cleanup_warning(
        observation: FileObservation,
        cleanup_warning: StorageError,
    ) -> Self {
        Self {
            observation,
            cleanup_warnings: vec![cleanup_warning],
            durability_warnings: Vec::new(),
            retained_siblings: Vec::new(),
            parent_sync: (),
        }
    }

    /// Creates a verified replacement receipt with all post-commit warnings.
    pub const fn with_warnings(
        observation: FileObservation,
        cleanup_warnings: Vec<StorageError>,
        durability_warnings: Vec<StorageError>,
    ) -> Self {
        Self {
            observation,
            cleanup_warnings,
            durability_warnings,
            retained_siblings: Vec::new(),
            parent_sync: (),
        }
    }
}

impl<P> ReplaceReceipt<P> {
    /// Creates a verified replacement receipt with its exact parent barrier.
    pub const fn with_parent_sync(
        observation: FileObservation,
        cleanup_warnings: Vec<StorageError>,
        durability_warnings: Vec<StorageError>,
        parent_sync: P,
    ) -> Self {
        Self {
            observation,
            cleanup_warnings,
            durability_warnings,
            retained_siblings: Vec::new(),
            parent_sync,
        }
    }

    /// Attaches siblings verified after commit.
    pub fn with_retained_siblings(mut self, retained_siblings: Vec<RetainedSaveSibling>) -> Self {
        self.retained_siblings = retained_siblings;
        self
    }

    /// Returns the committed destination observation.
    pub const fn observation(&self) -> FileObservation {
        self.observation
    }

    /// Returns a post-commit backup or temporary cleanup warning, if any.
    pub fn cleanup_warnings(&self) -> &[StorageError] {
        &self.cleanup_warnings
    }

    /// Returns post-commit persistence-barrier warnings.
    pub fn durability_warnings(&self) -> &[StorageError] {
        &self.durability_warnings
    }

    pub(crate) fn into_parts(
        self,
    ) -> (
        FileObservation,
        Vec<StorageError>,
        Vec<StorageError>,
        Vec<RetainedSaveSibling>,
        P,
    ) {
        (
            self.observation,
            self.cleanup_warnings,
            self.durability_warnings,
            self.retained_siblings,
            self.parent_sync,
        )
    }
}

/// Result of the commit-point platform operation.
#[derive(Debug)]
pub enum ReplaceOutcome<T, P = ()> {
    /// The new bytes are the destination and were verified.
    Committed(ReplaceReceipt<P>),
    /// The destination changed before the commit point.
    Conflict {
        /// Still-private temporary file.
        temporary: T,
        /// Destination state observed at the conflicting commit point.
        actual: TargetState,
    },
    /// The adapter proved that the destination did not commit.
    NotCommitted {
        /// Still-private temporary file.
        temporary: T,
        /// Commit operation failure.
        error: StorageError,
    },
    /// The platform operation may have changed one or more path entries.
    CommitStateUnknown {
        /// Failure requiring path reconciliation or user intervention.
        error: StorageError,
        /// Actionable description of the retained or expected recovery artifact.
        recovery_artifact: StorageError,
    },
}

/// Strength of the completed persistence barrier.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Durability {
    /// File data, file metadata, and the destination directory entry were synced.
    FileAndDirectorySynced,
    /// File data and metadata were synced, but name durability is unproven.
    FileSynced,
    /// The filesystem or transport exposes only weaker persistence semantics.
    BestEffort,
}

/// Result of the post-commit directory or platform persistence barrier.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum DurabilityOutcome {
    /// The adapter reached the stated durability level without an error.
    Achieved(Durability),
    /// Commit succeeded, but a later barrier failed or was only partly supported.
    Warning {
        /// Durability level still known to have been reached.
        achieved: Durability,
        /// Post-commit persistence failure.
        error: StorageError,
    },
}

/// Independent warnings that can occur after the destination has committed.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct SaveWarnings {
    cleanup: Vec<StorageError>,
    durability: Vec<StorageError>,
    retained: Vec<RetainedSaveSibling>,
}

impl SaveWarnings {
    /// Creates the independent warnings retained after a successful commit.
    pub const fn new(cleanup: Vec<StorageError>, durability: Vec<StorageError>) -> Self {
        Self {
            cleanup,
            durability,
            retained: Vec::new(),
        }
    }

    /// Records siblings whose open-handle identity was verified after commit.
    #[must_use]
    pub fn with_retained(mut self, retained: Vec<RetainedSaveSibling>) -> Self {
        self.retained = retained;
        self
    }

    /// Returns siblings eligible for a later identity-checked removal attempt.
    pub fn retained(&self) -> &[RetainedSaveSibling] {
        &self.retained
    }

    /// Returns a backup or temporary cleanup warning, if any.
    pub fn cleanup(&self) -> &[StorageError] {
        &self.cleanup
    }

    /// Returns all post-commit persistence-barrier warnings.
    pub fn durability(&self) -> &[StorageError] {
        &self.durability
    }

    /// Returns whether neither post-commit warning occurred.
    pub const fn is_empty(&self) -> bool {
        self.cleanup.is_empty() && self.durability.is_empty() && self.retained.is_empty()
    }
}

/// Exact result of attempting to save one immutable revision.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum SaveOutcome {
    /// The snapshot committed to the destination.
    Committed {
        /// Revision contained in the committed snapshot.
        revision: Revision,
        /// Strongest persistence level reached.
        durability: Durability,
        /// Verified destination facts after commit.
        observation: FileObservation,
        /// Independent cleanup and persistence warnings after commit.
        warnings: SaveWarnings,
    },
    /// A different destination version was observed before commit.
    Conflict {
        /// Revision that was not committed.
        revision: Revision,
        /// Destination state required by the snapshot.
        expected: TargetExpectation,
        /// Destination state that prevented commit.
        actual: TargetState,
        /// Cleanup failure for the private temporary file, if any.
        cleanup_error: Option<StorageError>,
    },
    /// The adapter proved that the snapshot did not commit.
    NotCommitted {
        /// Revision that was not committed.
        revision: Revision,
        /// Failure before or at the commit point.
        error: StorageError,
        /// Cleanup failure for the private temporary file, if any.
        cleanup_error: Option<StorageError>,
    },
    /// The platform may have changed the destination despite reporting failure.
    CommitStateUnknown {
        /// Revision whose commit state is unknown.
        revision: Revision,
        /// Failure requiring reconciliation and recovery retention.
        error: StorageError,
        /// Actionable description of the retained or expected recovery artifact.
        recovery_artifact: StorageError,
    },
}

/// Effectful storage operations used by the pure save protocol.
pub trait Storage {
    /// Adapter-owned private temporary file.
    type Temporary;

    /// One-shot token for the exact parent used by a successful commit.
    type ParentSync;

    /// Inspects the final path without following an unsafe final link.
    ///
    /// # Errors
    ///
    /// Returns a stage-tagged error when destination facts cannot be read safely.
    fn inspect(&mut self, path: &Path, stage: SaveStage) -> Result<TargetState, StorageError>;

    /// Creates an unpredictable same-directory sibling with create-new semantics.
    ///
    /// # Errors
    ///
    /// Returns an error when the sibling cannot be created exclusively.
    fn create_unique_sibling(
        &mut self,
        destination: &Path,
    ) -> Result<Self::Temporary, TemporaryCreationFailure>;

    /// Writes all serialized bytes to the private temporary file.
    ///
    /// # Errors
    ///
    /// Returns an error when any byte cannot be written completely.
    fn write_all(
        &mut self,
        temporary: &mut Self::Temporary,
        bytes: &[u8],
    ) -> Result<(), StorageError>;

    /// Flushes user-space buffers associated with the temporary file.
    ///
    /// # Errors
    ///
    /// Returns an error when buffered bytes cannot be delivered to the file.
    fn flush(&mut self, temporary: &mut Self::Temporary) -> Result<(), StorageError>;

    /// Applies the ratified destination metadata policy before commit.
    ///
    /// # Errors
    ///
    /// Returns an error rather than silently dropping required metadata.
    fn apply_metadata(
        &mut self,
        temporary: &mut Self::Temporary,
        destination: &Path,
        source: Option<&FileObservation>,
    ) -> Result<(), StorageError>;

    /// Synchronizes temporary-file data and metadata.
    ///
    /// # Errors
    ///
    /// Returns an error when the platform cannot complete the file barrier.
    fn sync_file(&mut self, temporary: &mut Self::Temporary) -> Result<(), StorageError>;

    /// Commits by atomic replacement or exclusive creation.
    fn replace(
        &mut self,
        temporary: Self::Temporary,
        destination: &Path,
        expected: TargetState,
    ) -> ReplaceOutcome<Self::Temporary, Self::ParentSync>;

    /// Performs the post-commit directory or platform persistence barrier.
    fn sync_parent(&mut self, parent_sync: Self::ParentSync) -> DurabilityOutcome;

    /// Explicitly removes an uncommitted temporary file.
    ///
    /// # Errors
    ///
    /// Returns an error when the private artifact could not be removed.
    fn discard(&mut self, temporary: Self::Temporary) -> Result<(), StorageError>;
}

/// Executes the save protocol for one immutable snapshot.
pub fn save_snapshot<S: Storage>(storage: &mut S, snapshot: &SaveSnapshot) -> SaveOutcome {
    let initial = match storage.inspect(snapshot.target(), SaveStage::InspectInitial) {
        Ok(state) => state,
        Err(error) => {
            return SaveOutcome::NotCommitted {
                revision: snapshot.revision(),
                error,
                cleanup_error: None,
            };
        }
    };

    if !snapshot.expected().matches(initial) {
        return SaveOutcome::Conflict {
            revision: snapshot.revision(),
            expected: snapshot.expected(),
            actual: initial,
            cleanup_error: None,
        };
    }

    let mut temporary = match storage.create_unique_sibling(snapshot.target()) {
        Ok(temporary) => temporary,
        Err(failure) => {
            let (error, cleanup_error) = failure.into_parts();
            return SaveOutcome::NotCommitted {
                revision: snapshot.revision(),
                error,
                cleanup_error,
            };
        }
    };

    if let Err(error) = storage.write_all(&mut temporary, snapshot.bytes()) {
        return not_committed_with_cleanup(storage, snapshot.revision(), temporary, error);
    }
    if let Err(error) = storage.flush(&mut temporary) {
        return not_committed_with_cleanup(storage, snapshot.revision(), temporary, error);
    }

    let source = match initial {
        TargetState::Regular(observation) => Some(observation),
        TargetState::Missing | TargetState::Special(_) => None,
    };
    if let Err(error) = storage.apply_metadata(&mut temporary, snapshot.target(), source.as_ref()) {
        return not_committed_with_cleanup(storage, snapshot.revision(), temporary, error);
    }
    if let Err(error) = storage.sync_file(&mut temporary) {
        return not_committed_with_cleanup(storage, snapshot.revision(), temporary, error);
    }

    let revalidated = match storage.inspect(snapshot.target(), SaveStage::Revalidate) {
        Ok(state) => state,
        Err(error) => {
            return not_committed_with_cleanup(storage, snapshot.revision(), temporary, error);
        }
    };
    if revalidated != initial {
        return conflict_with_cleanup(storage, snapshot, temporary, revalidated);
    }

    match storage.replace(temporary, snapshot.target(), revalidated) {
        ReplaceOutcome::Committed(receipt) => {
            let (
                observation,
                cleanup_warnings,
                mut durability_warnings,
                retained_siblings,
                parent_sync,
            ) = receipt.into_parts();
            let file_barrier_failed = !durability_warnings.is_empty();
            let durability = match storage.sync_parent(parent_sync) {
                DurabilityOutcome::Achieved(durability) if !file_barrier_failed => durability,
                DurabilityOutcome::Achieved(_) => Durability::BestEffort,
                DurabilityOutcome::Warning { achieved, error } => {
                    durability_warnings.push(error);
                    if file_barrier_failed {
                        Durability::BestEffort
                    } else {
                        achieved
                    }
                }
            };
            SaveOutcome::Committed {
                revision: snapshot.revision(),
                durability,
                observation,
                warnings: SaveWarnings::new(cleanup_warnings, durability_warnings)
                    .with_retained(retained_siblings),
            }
        }
        ReplaceOutcome::Conflict { temporary, actual } => {
            conflict_with_cleanup(storage, snapshot, temporary, actual)
        }
        ReplaceOutcome::NotCommitted { temporary, error } => {
            not_committed_with_cleanup(storage, snapshot.revision(), temporary, error)
        }
        ReplaceOutcome::CommitStateUnknown {
            error,
            recovery_artifact,
        } => SaveOutcome::CommitStateUnknown {
            revision: snapshot.revision(),
            error,
            recovery_artifact,
        },
    }
}

fn not_committed_with_cleanup<S: Storage>(
    storage: &mut S,
    revision: Revision,
    temporary: S::Temporary,
    error: StorageError,
) -> SaveOutcome {
    SaveOutcome::NotCommitted {
        revision,
        error,
        cleanup_error: storage.discard(temporary).err(),
    }
}

fn conflict_with_cleanup<S: Storage>(
    storage: &mut S,
    snapshot: &SaveSnapshot,
    temporary: S::Temporary,
    actual: TargetState,
) -> SaveOutcome {
    SaveOutcome::Conflict {
        revision: snapshot.revision(),
        expected: snapshot.expected(),
        actual,
        cleanup_error: storage.discard(temporary).err(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug)]
    struct FakeTemporary {
        bytes: Vec<u8>,
    }

    #[derive(Clone, Copy)]
    enum ReplacementWarning {
        None,
        Cleanup,
        Durability,
    }

    struct FakeStorage {
        destination: Option<(Vec<u8>, u128)>,
        fail_at: Option<SaveStage>,
        cleanup_fails: bool,
        create_cleanup_fails: bool,
        race_on_revalidate: Option<Vec<u8>>,
        race_on_replace: Option<Vec<u8>>,
        unknown_after_replace: bool,
        replacement_warning: ReplacementWarning,
        durability: DurabilityOutcome,
        calls: Vec<SaveStage>,
        next_identity: u128,
        parent_sync_token: u64,
        consumed_parent_sync_token: Option<u64>,
    }

    impl FakeStorage {
        fn existing(bytes: &[u8]) -> Self {
            Self {
                destination: Some((bytes.to_vec(), 1)),
                fail_at: None,
                cleanup_fails: false,
                create_cleanup_fails: false,
                race_on_revalidate: None,
                race_on_replace: None,
                unknown_after_replace: false,
                replacement_warning: ReplacementWarning::None,
                durability: DurabilityOutcome::Achieved(Durability::FileAndDirectorySynced),
                calls: Vec::new(),
                next_identity: 2,
                parent_sync_token: 41,
                consumed_parent_sync_token: None,
            }
        }

        fn missing() -> Self {
            let mut storage = Self::existing(b"");
            storage.destination = None;
            storage
        }

        fn state(&self) -> TargetState {
            self.destination
                .as_ref()
                .map_or(TargetState::Missing, |(bytes, id)| {
                    TargetState::Regular(observation(bytes, *id))
                })
        }

        fn expectation(&self) -> TargetExpectation {
            match self.state() {
                TargetState::Missing => TargetExpectation::Missing,
                TargetState::Regular(observation) => TargetExpectation::Existing(observation),
                TargetState::Special(_) => unreachable!("the fake stores only regular files"),
            }
        }

        fn destination_bytes(&self) -> Option<&[u8]> {
            self.destination.as_ref().map(|(bytes, _)| bytes.as_slice())
        }

        fn enter(&mut self, stage: SaveStage) -> Result<(), StorageError> {
            self.calls.push(stage);
            if self.fail_at == Some(stage) {
                Err(StorageError::new(stage, "injected failure"))
            } else {
                Ok(())
            }
        }

        fn replace_destination(&mut self, bytes: Vec<u8>) -> FileObservation {
            let identity = self.next_identity;
            self.next_identity += 1;
            let observation = observation(&bytes, identity);
            self.destination = Some((bytes, identity));
            observation
        }
    }

    impl Storage for FakeStorage {
        type Temporary = FakeTemporary;
        type ParentSync = u64;

        fn inspect(&mut self, _path: &Path, stage: SaveStage) -> Result<TargetState, StorageError> {
            self.enter(stage)?;
            if stage == SaveStage::Revalidate
                && let Some(bytes) = self.race_on_revalidate.take()
            {
                self.replace_destination(bytes);
            }
            Ok(self.state())
        }

        fn create_unique_sibling(
            &mut self,
            _destination: &Path,
        ) -> Result<Self::Temporary, TemporaryCreationFailure> {
            if let Err(error) = self.enter(SaveStage::CreateTemporary) {
                let cleanup_error = self.create_cleanup_fails.then(|| {
                    StorageError::new(SaveStage::Cleanup, "injected retained creation artifact")
                });
                return Err(TemporaryCreationFailure::new(error, cleanup_error));
            }
            Ok(FakeTemporary { bytes: Vec::new() })
        }

        fn write_all(
            &mut self,
            temporary: &mut Self::Temporary,
            bytes: &[u8],
        ) -> Result<(), StorageError> {
            if let Err(error) = self.enter(SaveStage::Write) {
                temporary.bytes.extend_from_slice(&bytes[..bytes.len() / 2]);
                return Err(error);
            }
            temporary.bytes.extend_from_slice(bytes);
            Ok(())
        }

        fn flush(&mut self, _temporary: &mut Self::Temporary) -> Result<(), StorageError> {
            self.enter(SaveStage::Flush)
        }

        fn apply_metadata(
            &mut self,
            _temporary: &mut Self::Temporary,
            _destination: &Path,
            _source: Option<&FileObservation>,
        ) -> Result<(), StorageError> {
            self.enter(SaveStage::ApplyMetadata)
        }

        fn sync_file(&mut self, _temporary: &mut Self::Temporary) -> Result<(), StorageError> {
            self.enter(SaveStage::SyncFile)
        }

        fn replace(
            &mut self,
            temporary: Self::Temporary,
            _destination: &Path,
            expected: TargetState,
        ) -> ReplaceOutcome<Self::Temporary, Self::ParentSync> {
            if let Err(error) = self.enter(SaveStage::Replace) {
                return ReplaceOutcome::NotCommitted { temporary, error };
            }

            if let Some(bytes) = self.race_on_replace.take() {
                self.replace_destination(bytes);
                return ReplaceOutcome::Conflict {
                    temporary,
                    actual: self.state(),
                };
            }

            if self.unknown_after_replace {
                self.replace_destination(temporary.bytes);
                return ReplaceOutcome::CommitStateUnknown {
                    error: StorageError::new(SaveStage::Reconcile, "injected indeterminate commit"),
                    recovery_artifact: StorageError::new(
                        SaveStage::Cleanup,
                        "in-memory recovery artifact retained for reconciliation",
                    ),
                };
            }

            if self.state() != expected {
                return ReplaceOutcome::Conflict {
                    temporary,
                    actual: self.state(),
                };
            }

            let observation = self.replace_destination(temporary.bytes);
            match self.replacement_warning {
                ReplacementWarning::Durability => {
                    ReplaceOutcome::Committed(ReplaceReceipt::with_parent_sync(
                        observation,
                        Vec::new(),
                        vec![StorageError::new(
                            SaveStage::SyncFile,
                            "injected post-commit file barrier failure",
                        )],
                        self.parent_sync_token,
                    ))
                }
                ReplacementWarning::Cleanup => {
                    ReplaceOutcome::Committed(ReplaceReceipt::with_parent_sync(
                        observation,
                        vec![StorageError::new(
                            SaveStage::Cleanup,
                            "injected post-commit cleanup failure",
                        )],
                        Vec::new(),
                        self.parent_sync_token,
                    ))
                }
                ReplacementWarning::None => {
                    ReplaceOutcome::Committed(ReplaceReceipt::with_parent_sync(
                        observation,
                        Vec::new(),
                        Vec::new(),
                        self.parent_sync_token,
                    ))
                }
            }
        }

        fn sync_parent(&mut self, parent_sync: Self::ParentSync) -> DurabilityOutcome {
            self.consumed_parent_sync_token = Some(parent_sync);
            if let Err(error) = self.enter(SaveStage::SyncParent) {
                return DurabilityOutcome::Warning {
                    achieved: Durability::FileSynced,
                    error,
                };
            }
            self.durability.clone()
        }

        fn discard(&mut self, _temporary: Self::Temporary) -> Result<(), StorageError> {
            self.calls.push(SaveStage::Cleanup);
            if self.cleanup_fails {
                Err(StorageError::new(
                    SaveStage::Cleanup,
                    "injected cleanup failure",
                ))
            } else {
                Ok(())
            }
        }
    }

    fn observation(bytes: &[u8], identity: u128) -> FileObservation {
        FileObservation::new(
            FileIdentity::new(7, identity),
            ContentFingerprint::from_bytes(bytes),
            bytes.len() as u64,
            1,
            FileChangeToken::new(identity as i64, 0),
        )
    }

    fn snapshot(storage: &FakeStorage, revision: u64, bytes: &[u8]) -> SaveSnapshot {
        SaveSnapshot::new(
            Revision::new(revision),
            PathBuf::from("note.txt"),
            storage.expectation(),
            bytes.to_vec(),
        )
    }

    #[test]
    fn successful_save_commits_exact_bytes_in_protocol_order() {
        let mut storage = FakeStorage::existing(b"old");
        let snapshot = snapshot(&storage, 9, b"complete new content");

        let outcome = save_snapshot(&mut storage, &snapshot);

        assert!(matches!(
            outcome,
            SaveOutcome::Committed {
                revision,
                durability: Durability::FileAndDirectorySynced,
                ref warnings,
                ..
            } if revision == Revision::new(9) && warnings.is_empty()
        ));
        assert_eq!(
            storage.destination_bytes(),
            Some(b"complete new content".as_slice())
        );
        assert_eq!(
            storage.calls,
            [
                SaveStage::InspectInitial,
                SaveStage::CreateTemporary,
                SaveStage::Write,
                SaveStage::Flush,
                SaveStage::ApplyMetadata,
                SaveStage::SyncFile,
                SaveStage::Revalidate,
                SaveStage::Replace,
                SaveStage::SyncParent,
            ]
        );
        assert_eq!(storage.consumed_parent_sync_token, Some(41));
    }

    #[test]
    fn every_proven_precommit_failure_preserves_original_bytes() {
        for failed_stage in [
            SaveStage::InspectInitial,
            SaveStage::CreateTemporary,
            SaveStage::Write,
            SaveStage::Flush,
            SaveStage::ApplyMetadata,
            SaveStage::SyncFile,
            SaveStage::Revalidate,
            SaveStage::Replace,
        ] {
            let mut storage = FakeStorage::existing(b"irreplaceable original");
            storage.fail_at = Some(failed_stage);
            let snapshot = snapshot(&storage, 3, b"new bytes");

            let outcome = save_snapshot(&mut storage, &snapshot);

            assert!(
                matches!(outcome, SaveOutcome::NotCommitted { ref error, .. } if error.stage() == failed_stage),
                "wrong outcome at {failed_stage:?}: {outcome:?}"
            );
            assert_eq!(
                storage.destination_bytes(),
                Some(b"irreplaceable original".as_slice()),
                "destination changed at {failed_stage:?}"
            );
        }
    }

    #[test]
    fn initial_version_conflict_does_not_create_temporary_file() {
        let mut storage = FakeStorage::existing(b"version one");
        let snapshot = snapshot(&storage, 4, b"mine");
        storage.replace_destination(b"external version".to_vec());

        let outcome = save_snapshot(&mut storage, &snapshot);

        assert!(matches!(
            outcome,
            SaveOutcome::Conflict {
                cleanup_error: None,
                ..
            }
        ));
        assert_eq!(storage.calls, [SaveStage::InspectInitial]);
        assert_eq!(
            storage.destination_bytes(),
            Some(b"external version".as_slice())
        );
    }

    #[test]
    fn revalidation_conflict_discards_temporary_without_overwrite() {
        let mut storage = FakeStorage::existing(b"version one");
        let snapshot = snapshot(&storage, 5, b"mine");
        storage.race_on_revalidate = Some(b"external version".to_vec());

        let outcome = save_snapshot(&mut storage, &snapshot);

        assert!(matches!(
            outcome,
            SaveOutcome::Conflict {
                cleanup_error: None,
                ..
            }
        ));
        assert_eq!(
            storage.destination_bytes(),
            Some(b"external version".as_slice())
        );
        assert_eq!(storage.calls.last(), Some(&SaveStage::Cleanup));
        assert!(!storage.calls.contains(&SaveStage::Replace));
    }

    #[test]
    fn commit_point_conflict_does_not_overwrite_external_version() {
        let mut storage = FakeStorage::existing(b"version one");
        let snapshot = snapshot(&storage, 6, b"mine");
        storage.race_on_replace = Some(b"last instant external version".to_vec());

        let outcome = save_snapshot(&mut storage, &snapshot);

        assert!(matches!(
            outcome,
            SaveOutcome::Conflict {
                cleanup_error: None,
                ..
            }
        ));
        assert_eq!(
            storage.destination_bytes(),
            Some(b"last instant external version".as_slice())
        );
        assert_eq!(storage.calls.last(), Some(&SaveStage::Cleanup));
    }

    #[test]
    fn indeterminate_platform_result_is_never_reported_as_not_committed() {
        let mut storage = FakeStorage::existing(b"old");
        storage.unknown_after_replace = true;
        let snapshot = snapshot(&storage, 7, b"possibly committed");

        let outcome = save_snapshot(&mut storage, &snapshot);

        assert!(matches!(
            outcome,
            SaveOutcome::CommitStateUnknown {
                revision,
                ref error,
                ref recovery_artifact,
            }
                if revision == Revision::new(7) && error.stage() == SaveStage::Reconcile
                    && recovery_artifact.stage() == SaveStage::Cleanup
        ));
        assert_eq!(
            storage.destination_bytes(),
            Some(b"possibly committed".as_slice())
        );
        assert!(!storage.calls.contains(&SaveStage::Cleanup));
    }

    #[test]
    fn parent_sync_failure_reports_committed_with_warning() {
        let mut storage = FakeStorage::existing(b"old");
        storage.fail_at = Some(SaveStage::SyncParent);
        let snapshot = snapshot(&storage, 8, b"committed before warning");

        let outcome = save_snapshot(&mut storage, &snapshot);

        assert!(matches!(
            outcome,
            SaveOutcome::Committed {
                durability: Durability::FileSynced,
                ref warnings,
                ..
            } if warnings.durability().iter().any(|error| error.stage() == SaveStage::SyncParent)
                && warnings.cleanup().is_empty()
        ));
        assert_eq!(
            storage.destination_bytes(),
            Some(b"committed before warning".as_slice())
        );
    }

    #[test]
    fn warning_emptiness_checks_cleanup_and_durability_independently() {
        let cleanup = StorageError::new(SaveStage::Cleanup, "cleanup warning");
        let durability = StorageError::new(SaveStage::SyncParent, "durability warning");

        assert!(SaveWarnings::default().is_empty());
        assert!(!SaveWarnings::new(vec![cleanup.clone()], Vec::new()).is_empty());
        assert!(!SaveWarnings::new(Vec::new(), vec![durability.clone()]).is_empty());
        assert!(!SaveWarnings::new(vec![cleanup], vec![durability]).is_empty());
        let sibling = RetainedSaveSibling::new(
            std::path::PathBuf::from(".noter-save-aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.tmp"),
            FileIdentity::new(1, 2),
        );
        let retained_only = SaveWarnings::new(Vec::new(), Vec::new()).with_retained(vec![sibling]);
        assert!(!retained_only.is_empty());
        let observed = retained_only.retained();
        assert_eq!(observed.len(), 1);
        assert_eq!(
            observed[0].path(),
            std::path::Path::new(".noter-save-aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.tmp")
        );
        assert_eq!(observed[0].identity(), FileIdentity::new(1, 2));
    }

    #[test]
    fn committed_cleanup_and_durability_warnings_are_both_preserved() {
        let mut storage = FakeStorage::existing(b"old");
        storage.replacement_warning = ReplacementWarning::Cleanup;
        storage.fail_at = Some(SaveStage::SyncParent);
        let snapshot = snapshot(&storage, 12, b"committed with two warnings");

        let outcome = save_snapshot(&mut storage, &snapshot);

        assert!(matches!(
            outcome,
            SaveOutcome::Committed {
                durability: Durability::FileSynced,
                ref warnings,
                ..
            } if warnings.cleanup().iter().any(|error| error.stage() == SaveStage::Cleanup)
                && warnings.durability().iter().any(|error| error.stage() == SaveStage::SyncParent)
        ));
        assert_eq!(
            storage.destination_bytes(),
            Some(b"committed with two warnings".as_slice())
        );
    }

    #[test]
    fn file_and_parent_barrier_failures_are_both_preserved_and_downgrade_durability() {
        let mut storage = FakeStorage::existing(b"old");
        storage.replacement_warning = ReplacementWarning::Durability;
        storage.fail_at = Some(SaveStage::SyncParent);
        let snapshot = snapshot(&storage, 13, b"committed before two barrier failures");

        let outcome = save_snapshot(&mut storage, &snapshot);

        assert!(matches!(
            outcome,
            SaveOutcome::Committed {
                durability: Durability::BestEffort,
                ref warnings,
                ..
            } if warnings.durability().len() == 2
                && warnings.durability()[0].stage() == SaveStage::SyncFile
                && warnings.durability()[1].stage() == SaveStage::SyncParent
        ));
        assert_eq!(
            storage.destination_bytes(),
            Some(b"committed before two barrier failures".as_slice())
        );
    }

    #[test]
    fn file_barrier_failure_cannot_be_upgraded_by_a_successful_parent_barrier() {
        let mut storage = FakeStorage::existing(b"old");
        storage.replacement_warning = ReplacementWarning::Durability;
        let snapshot = snapshot(&storage, 14, b"committed before file barrier failure");

        let outcome = save_snapshot(&mut storage, &snapshot);

        assert!(matches!(
            outcome,
            SaveOutcome::Committed {
                durability: Durability::BestEffort,
                ref warnings,
                ..
            } if warnings.cleanup().is_empty()
                && warnings.durability().len() == 1
                && warnings.durability()[0].stage() == SaveStage::SyncFile
        ));
        assert_eq!(
            storage.destination_bytes(),
            Some(b"committed before file barrier failure".as_slice())
        );
    }

    #[test]
    fn cleanup_failure_is_preserved_beside_primary_failure() {
        let mut storage = FakeStorage::existing(b"old");
        storage.fail_at = Some(SaveStage::Write);
        storage.cleanup_fails = true;
        let snapshot = snapshot(&storage, 10, b"new");

        let outcome = save_snapshot(&mut storage, &snapshot);

        assert!(matches!(
            outcome,
            SaveOutcome::NotCommitted {
                ref error,
                cleanup_error: Some(ref cleanup),
                ..
            } if error.stage() == SaveStage::Write && cleanup.stage() == SaveStage::Cleanup
        ));
        assert_eq!(storage.destination_bytes(), Some(b"old".as_slice()));
    }

    #[test]
    fn creation_cleanup_failure_is_preserved_beside_primary_failure() {
        let mut storage = FakeStorage::existing(b"old");
        storage.fail_at = Some(SaveStage::CreateTemporary);
        storage.create_cleanup_fails = true;
        let snapshot = snapshot(&storage, 10, b"new");

        let outcome = save_snapshot(&mut storage, &snapshot);

        assert!(matches!(
            outcome,
            SaveOutcome::NotCommitted {
                ref error,
                cleanup_error: Some(ref cleanup),
                ..
            } if error.stage() == SaveStage::CreateTemporary
                && cleanup.stage() == SaveStage::Cleanup
                && cleanup.message().contains("retained creation artifact")
        ));
        assert_eq!(storage.destination_bytes(), Some(b"old".as_slice()));
        assert_eq!(
            storage.calls,
            [SaveStage::InspectInitial, SaveStage::CreateTemporary]
        );
    }

    #[test]
    fn absent_destination_uses_exclusive_creation_contract() {
        let mut storage = FakeStorage::missing();
        let snapshot = snapshot(&storage, 11, b"brand new");

        let outcome = save_snapshot(&mut storage, &snapshot);

        assert!(matches!(outcome, SaveOutcome::Committed { .. }));
        assert_eq!(storage.destination_bytes(), Some(b"brand new".as_slice()));
    }

    #[test]
    fn domain_values_retain_exact_adapter_data() {
        let identity = FileIdentity::new(12, 34);
        let fingerprint = ContentFingerprint::new([5; 32]);
        let change_token = FileChangeToken::new(67, 89);
        let observation = FileObservation::new(identity, fingerprint, 56, 2, change_token);
        let snapshot = SaveSnapshot::new(
            Revision::new(78),
            PathBuf::from("note.txt"),
            TargetExpectation::Existing(observation),
            vec![1, 2, 3],
        );
        let error = StorageError::new(SaveStage::Write, "safe diagnostic");
        let cleanup = StorageError::new(SaveStage::Cleanup, "retained candidate");
        let creation_failure = TemporaryCreationFailure::new(error.clone(), Some(cleanup.clone()));
        let receipt = ReplaceReceipt::with_warnings(
            observation,
            Vec::new(),
            vec![StorageError::new(
                SaveStage::SyncFile,
                "file barrier failed",
            )],
        );

        assert_eq!(identity.volume(), 12);
        assert_eq!(identity.file(), 34);
        assert_eq!(identity.quality(), IdentityQuality::Preferred);
        assert_eq!(
            FileIdentity::reduced(12, 34).quality(),
            IdentityQuality::Reduced
        );
        assert_eq!(fingerprint.as_bytes(), &[5; 32]);
        assert_eq!(observation.identity(), identity);
        assert_eq!(observation.fingerprint(), fingerprint);
        assert_eq!(observation.length(), 56);
        assert_eq!(observation.link_count(), 2);
        assert_eq!(observation.change_token(), change_token);
        assert_eq!(change_token.primary(), 67);
        assert_eq!(change_token.secondary(), 89);
        assert_eq!(snapshot.revision(), Revision::new(78));
        assert_eq!(snapshot.target(), Path::new("note.txt"));
        assert_eq!(snapshot.bytes(), &[1, 2, 3]);
        assert_eq!(error.message(), "safe diagnostic");
        assert_eq!(creation_failure.error(), &error);
        assert_eq!(creation_failure.cleanup_error(), Some(&cleanup));
        assert_eq!(receipt.cleanup_warnings().len(), 0);
        assert_eq!(receipt.durability_warnings().len(), 1);
        assert_eq!(
            receipt.durability_warnings()[0].stage(),
            SaveStage::SyncFile
        );
    }

    #[test]
    fn content_fingerprints_match_official_blake3_vectors() {
        assert_eq!(
            ContentFingerprint::from_bytes(b"").as_bytes(),
            &[
                0xaf, 0x13, 0x49, 0xb9, 0xf5, 0xf9, 0xa1, 0xa6, 0xa0, 0x40, 0x4d, 0xea, 0x36, 0xdc,
                0xc9, 0x49, 0x9b, 0xcb, 0x25, 0xc9, 0xad, 0xc1, 0x12, 0xb7, 0xcc, 0x9a, 0x93, 0xca,
                0xe4, 0x1f, 0x32, 0x62,
            ]
        );
        assert_eq!(
            ContentFingerprint::from_bytes(&[0]).as_bytes(),
            &[
                0x2d, 0x3a, 0xde, 0xdf, 0xf1, 0x1b, 0x61, 0xf1, 0x4c, 0x88, 0x6e, 0x35, 0xaf, 0xa0,
                0x36, 0x73, 0x6d, 0xcd, 0x87, 0xa7, 0x4d, 0x27, 0xb5, 0xc1, 0x51, 0x02, 0x25, 0xd0,
                0xf5, 0x92, 0xe2, 0x13,
            ]
        );
    }

    #[test]
    fn reader_fingerprint_matches_in_memory_fingerprint() -> io::Result<()> {
        let bytes = b"content supplied through a reader";

        assert_eq!(
            ContentFingerprint::from_reader(bytes.as_slice())?,
            ContentFingerprint::from_bytes(bytes)
        );
        Ok(())
    }

    #[test]
    fn reader_fingerprint_propagates_read_failure() {
        struct FailedReader;

        impl Read for FailedReader {
            fn read(&mut self, _buffer: &mut [u8]) -> io::Result<usize> {
                Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "injected read failure",
                ))
            }
        }

        let error = ContentFingerprint::from_reader(FailedReader)
            .expect_err("an incomplete read must not produce a fingerprint");

        assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
    }
}
