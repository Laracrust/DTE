//! The recording document store.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use async_trait::async_trait;
use laravel::Application;
use laravel::queue::{self, QueueFake};

use crate::contracts::{DocumentStore, NewDocument};
use crate::enums::DteType;
use crate::jobs::CompileDte;
use crate::lifecycle::DatabaseStore;
use crate::models::SiiDte;

/// What the builders stored, in order.
#[derive(Default)]
struct Recorder(Mutex<Vec<(NewDocument, SiiDte)>>);

impl Recorder {
    /// The records; a panic elsewhere does not lose them.
    fn records(&self) -> MutexGuard<'_, Vec<(NewDocument, SiiDte)>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[async_trait]
impl DocumentStore for Recorder {
    async fn persist(&self, document: NewDocument) -> laravel::Result<SiiDte> {
        let dte = DatabaseStore.persist(document.clone()).await?;

        self.records().push((document, dte.clone()));

        Ok(dte)
    }
}

/// Records the documents the builders store, and keeps their compilation off the queue.
///
/// The documents are still written to the test database, so `build_sync` and `send` work as
/// usual. `build` leaves them pending: only [`CompileDte`] is faked, other jobs run. The fake
/// lasts while this value does.
pub struct DteFake {
    recorder: Arc<Recorder>,
    queue: QueueFake,
}

impl DteFake {
    /// Replaces the [`DocumentStore`] of `app`. Call it before building documents.
    #[must_use]
    pub fn install(app: &Application) -> Self {
        let recorder = Arc::new(Recorder::default());

        app.swap_as(Arc::clone(&recorder) as Arc<dyn DocumentStore>);

        Self {
            recorder,
            queue: queue::fake().only::<CompileDte>(),
        }
    }

    /// The queue fake that holds the compilations `build` asked for.
    #[must_use]
    pub fn queue(&self) -> &QueueFake {
        &self.queue
    }

    /// The input of every stored document, with its payload blocks and totals. A rebuilt one has
    /// `existing` set.
    #[must_use]
    pub fn documents(&self) -> Vec<NewDocument> {
        let records = self.recorder.records();

        records.iter().map(|(input, _)| input.clone()).collect()
    }

    /// Every stored document, as the row was when stored: a later compilation is not reflected.
    #[must_use]
    pub fn created(&self) -> Vec<SiiDte> {
        let records = self.recorder.records();

        records.iter().map(|(_, dte)| dte.clone()).collect()
    }

    /// The stored documents of one type.
    #[must_use]
    pub fn created_for(&self, document_type: DteType) -> Vec<SiiDte> {
        let mut created = self.created();

        created.retain(|dte| u32::from(dte.document_type) == document_type.code());
        created
    }

    /// The latest stored document, `None` when there is none.
    #[must_use]
    pub fn last_created(&self) -> Option<SiiDte> {
        self.created().pop()
    }

    /// Forgets the records.
    pub fn flush(&self) {
        self.recorder.records().clear();
    }

    /// Asserts at least one document was stored.
    ///
    /// # Panics
    ///
    /// When there is none.
    #[track_caller]
    pub fn assert_created(&self) {
        assert!(!self.created().is_empty(), "No documents were created.");
    }

    /// Asserts exactly `times` documents were stored.
    ///
    /// # Panics
    ///
    /// When the count differs.
    #[track_caller]
    pub fn assert_created_times(&self, times: usize) {
        let count = self.created().len();

        assert!(
            count == times,
            "Expected {times} documents to be created, but {count} were created."
        );
    }

    /// Asserts at least one document of the type was stored.
    ///
    /// # Panics
    ///
    /// When there is none.
    #[track_caller]
    pub fn assert_created_for(&self, document_type: DteType) {
        assert!(
            !self.created_for(document_type).is_empty(),
            "No documents of type {} were created.",
            document_type.code()
        );
    }

    /// Asserts exactly `times` documents of the type were stored.
    ///
    /// # Panics
    ///
    /// When the count differs.
    #[track_caller]
    pub fn assert_created_for_times(&self, document_type: DteType, times: usize) {
        let count = self.created_for(document_type).len();

        assert!(
            count == times,
            "Expected {times} documents of type {} to be created, but {count} were created.",
            document_type.code()
        );
    }

    /// Asserts nothing was stored.
    ///
    /// # Panics
    ///
    /// When a document was stored.
    #[track_caller]
    pub fn assert_not_created(&self) {
        self.assert_created_times(0);
    }
}
