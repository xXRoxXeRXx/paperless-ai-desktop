//! Two Accounts synchronizing at once, one per kind of Instance: everything of the app below the
//! commands, with a [`FakeInstance`] behind each Account.

use super::tests::LockableStore;
use super::*;
use crate::credentials::MemoryStore;
use crate::db::local_files::{self, LocalFile, LocalFileState};
use crate::instance::fake::CallKind;
use crate::instance::ngx::NgxServer;
use crate::instance::{
    ArchiveMode, FakeInstance, InstanceError, InstanceKind, PaperlessAiClient, PaperlessNgxClient,
};
use crate::sync::queue_runner::DEFAULT_UPLOAD_PARALLELISM;
use crate::watched_folders;
use std::collections::BTreeSet;
use std::future::Future;
use std::path::Path;
use std::time::Duration;

/// Leads each Account to its fake, by the kind of Instance.
struct Fakes {
    ai: Arc<FakeInstance>,
    ngx: Arc<FakeInstance>,
}

impl InstanceConnector for Fakes {
    fn paperless_ai(&self, _: &StoredAccount) -> Option<Arc<dyn PaperlessAiClient>> {
        Some(self.ai.clone())
    }

    fn paperless_ngx(
        &self,
        _: &StoredAccount,
        _: Option<u32>,
    ) -> Option<Arc<dyn PaperlessNgxClient>> {
        Some(self.ngx.clone())
    }
}

/// One Account with the Instance it belongs to.
struct Side {
    runtime: AccountRuntime,
    fake: Arc<FakeInstance>,
}

impl Side {
    /// Adds a Watched Folder, as the command does.
    async fn watch(&self, folder: &Path) {
        let folder = watched_folders::add_on_volumes(
            &self.runtime.pool,
            &self.runtime.volumes,
            folder.to_str().unwrap(),
            None,
        )
        .await
        .unwrap();
        self.runtime
            .watcher
            .watch_all(&self.runtime.pool)
            .await
            .unwrap();
        self.runtime.scans.request(folder.id);
    }

    async fn rows(&self) -> Vec<LocalFile> {
        let mut rows = Vec::new();
        for folder in db::folders::get_folders(&self.runtime.pool).await.unwrap() {
            rows.extend(
                local_files::list_for_folder(&self.runtime.pool, folder.id)
                    .await
                    .unwrap(),
            );
        }
        rows
    }

    /// Waits until `count` Local Files are known and all of them are synchronized.
    async fn synchronized(&self, count: usize) {
        wait_until("Synchronization", || async {
            // The runner looks for new work only every few seconds.
            self.runtime.engine.wake();
            let rows = self.rows().await;
            rows.len() == count
                && rows
                    .iter()
                    .all(|row| row.state == LocalFileState::Synchronized)
        })
        .await;
    }

    fn filenames(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .fake
            .documents()
            .into_iter()
            .map(|document| document.filename)
            .collect();
        names.sort();
        names
    }
}

struct TwoAccounts {
    accounts: Accounts,
    ai: Side,
    ngx: Side,
    dir: tempfile::TempDir,
}

impl TwoAccounts {
    async fn new(ai: FakeInstance, ngx: FakeInstance) -> Self {
        let (ai, ngx) = (Arc::new(ai), Arc::new(ngx));
        let dir = tempfile::tempdir().unwrap();
        let accounts = Accounts::load(Shared {
            data_dir: dir.path().join("data"),
            app_pool: db::open_app(&db::app_database_path(&dir.path().join("data")))
                .await
                .unwrap(),
            credentials: Arc::new(MemoryStore::default()),
            connector: Arc::new(Fakes {
                ai: ai.clone(),
                ngx: ngx.clone(),
            }),
            hasher: Hasher::default(),
            events: Arc::new(|_, _| {}),
        })
        .await
        .unwrap();
        let server = NgxServer {
            api_version: 10,
            server_api_version: 10,
            version: Some("3.0.0".into()),
        };
        let signed_in_ai = SignInRefresh::PaperlessAi {
            client: ai.as_ref(),
            issued_key: false,
        };
        let ai_runtime = sign_in(&accounts, InstanceKind::PaperlessAi, signed_in_ai).await;
        let ngx_runtime = sign_in(
            &accounts,
            InstanceKind::PaperlessNgx,
            SignInRefresh::PaperlessNgx(&server),
        )
        .await;
        Self {
            accounts,
            ai: Side {
                runtime: ai_runtime,
                fake: ai,
            },
            ngx: Side {
                runtime: ngx_runtime,
                fake: ngx,
            },
            dir,
        }
    }

    /// A new directory with `count` files named `<name>-<n>.pdf`, each with its own content.
    fn directory(&self, name: &str, count: usize) -> PathBuf {
        let folder = self.dir.path().join(name);
        std::fs::create_dir(&folder).unwrap();
        for n in 0..count {
            write(&folder, &format!("{name}-{n:02}.pdf"));
        }
        folder
    }

    async fn quit(self) {
        self.ai.runtime.stop().await;
        self.ngx.runtime.stop().await;
        self.accounts.shared.app_pool.close().await;
    }
}

async fn sign_in(
    accounts: &Accounts,
    kind: InstanceKind,
    refresh: SignInRefresh<'_>,
) -> AccountRuntime {
    let credentials = StoredAccount {
        kind,
        instance_url: "http://instance.invalid".into(),
        credential: format!("{kind:?}"),
        user_id: "1".into(),
        display_name: None,
    };
    match accounts.complete_sign_in(credentials, refresh).await {
        SignInOutcome::SignedIn { account, .. } => accounts.get(account.id).unwrap(),
        outcome => panic!("signed in, not {outcome:?}"),
    }
}

/// Writes a file whose content is its name.
fn write(folder: &Path, name: &str) {
    std::fs::write(folder.join(name), name).unwrap();
}

fn names(name: &str, count: usize) -> Vec<String> {
    (0..count).map(|n| format!("{name}-{n:02}.pdf")).collect()
}

/// Waits until `done`, at most 30 seconds.
async fn wait_until<F: Future<Output = bool>>(what: &str, done: impl Fn() -> F) {
    let waiting = async {
        while !done().await {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(30), waiting)
        .await
        .unwrap_or_else(|_| panic!("{what} did not happen"));
}

#[tokio::test(flavor = "multi_thread")]
async fn each_document_arrives_only_at_the_instance_of_its_account() {
    const FILES: usize = 24;
    let delay = Duration::from_millis(100);
    let two = TwoAccounts::new(
        FakeInstance::builtin().with_upload_delay(delay),
        FakeInstance::ngx(10).with_upload_delay(delay),
    )
    .await;
    let private = two.directory("private", FILES);
    let company = two.directory("company", FILES);
    two.ai.watch(&private).await;
    two.ngx.watch(&company).await;
    tokio::join!(two.ai.synchronized(FILES), two.ngx.synchronized(FILES));

    assert_eq!(two.ai.filenames(), names("private", FILES));
    assert_eq!(two.ngx.filenames(), names("company", FILES));
    for side in [&two.ai, &two.ngx] {
        assert_eq!(
            side.fake.most_uploads_in_flight(),
            DEFAULT_UPLOAD_PARALLELISM,
            "the limit holds for each Account separately"
        );
    }
    two.quit().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_directory_of_both_accounts_reaches_both_instances() {
    let two = TwoAccounts::new(FakeInstance::builtin(), FakeInstance::ngx(10)).await;
    // So the same file gets different Document ids.
    for n in 0..100 {
        two.ngx.fake.add_document(&format!("other-{n}"));
    }
    let shared = two.directory("shared", 5);
    two.ai.watch(&shared).await;
    two.ngx.watch(&shared).await;
    tokio::join!(two.ai.synchronized(5), two.ngx.synchronized(5));
    // Both Accounts watch the directory, too.
    write(&shared, "shared-05.pdf");
    tokio::join!(two.ai.synchronized(6), two.ngx.synchronized(6));

    assert_eq!(two.ai.filenames(), names("shared", 6));
    assert_eq!(two.ngx.fake.documents().len(), 106);
    for side in [&two.ai, &two.ngx] {
        let mut linked = BTreeSet::new();
        for row in side.rows().await {
            let id = row.linked_document_id.expect("a Linked Document");
            let document = side.fake.document(id).expect("at this Account's Instance");
            assert_eq!(document.filename, row.relative_path);
            linked.insert(id);
        }
        assert_eq!(linked.len(), 6);
    }
    two.quit().await;
}

/// FR-8: two Accounts log the same paths, so only the id tells their lines apart.
#[tokio::test(flavor = "multi_thread")]
async fn log_lines_about_synchronization_name_the_account() {
    logging::capture::install();
    let two = TwoAccounts::new(FakeInstance::builtin(), FakeInstance::ngx(10)).await;
    let shared = two.directory("logged", 3);
    two.ai.watch(&shared).await;
    two.ngx.watch(&shared).await;
    tokio::join!(two.ai.synchronized(3), two.ngx.synchronized(3));
    let ids = [two.ai.runtime.id, two.ngx.runtime.id];
    // Unique to this test. The app may log the whole path in another spelling.
    let directory = two.dir.path().file_name().unwrap().to_owned();
    two.quit().await;

    let lines = logging::capture::lines_with(directory.to_str().unwrap());
    let of = |id: i64| {
        let name = format!(" Account {id}: ");
        lines.iter().filter(move |line| line.contains(&name))
    };
    for id in ids {
        for n in 0..3 {
            let file = format!("logged-{n:02}.pdf");
            assert!(
                of(id).any(|line| line.contains(&file)),
                "no line of Account {id} about {file} in {lines:#?}"
            );
        }
        for step in ["started", "finished"] {
            let run = format!(" Account {id}: Synchronization {step}: ");
            assert!(!logging::capture::lines_with(&run).is_empty(), "{run}");
        }
    }
    assert_eq!(
        ids.map(|id| of(id).count()).iter().sum::<usize>(),
        lines.len(),
        "a line without its Account in {lines:#?}"
    );
}

#[derive(Debug, Clone, Copy)]
enum Trouble {
    Offline,
    SignInRequired,
    Paused,
}

/// The Account in trouble keeps its files, while the other one synchronizes and stays synchronized.
async fn trouble_stays_with_its_account(trouble: Trouble, ngx_in_trouble: bool) {
    let mut fakes = [FakeInstance::builtin(), FakeInstance::ngx(10)];
    if matches!(trouble, Trouble::SignInRequired) {
        let index = usize::from(ngx_in_trouble);
        let [ai, ngx] = fakes;
        fakes = if index == 0 {
            [ai.signed_out(), ngx]
        } else {
            [ai, ngx.signed_out()]
        };
    }
    let [ai, ngx] = fakes;
    let two = TwoAccounts::new(ai, ngx).await;
    let (troubled, healthy) = if ngx_in_trouble {
        (&two.ngx, &two.ai)
    } else {
        (&two.ai, &two.ngx)
    };
    let expected = match trouble {
        Trouble::Offline => {
            troubled.fake.set_offline(true);
            SyncStatus::Offline
        }
        Trouble::SignInRequired => SyncStatus::SignInRequired,
        Trouble::Paused => {
            troubled.runtime.engine.pause().await.unwrap();
            SyncStatus::Paused
        }
    };
    let shared = two.directory("shared", 5);
    troubled.watch(&shared).await;
    wait_until("the trouble", || async {
        troubled.runtime.engine.wake();
        troubled.rows().await.len() == 5 && troubled.runtime.engine.status() == expected
    })
    .await;

    healthy.watch(&shared).await;
    healthy.synchronized(5).await;
    wait_until("the state Synchronized", || async {
        healthy.runtime.engine.status() == SyncStatus::Synchronized
    })
    .await;

    assert_eq!(healthy.filenames(), names("shared", 5));
    assert_eq!(troubled.runtime.engine.status(), expected, "{trouble:?}");
    assert!(troubled.fake.documents().is_empty());
    assert!(troubled
        .rows()
        .await
        .iter()
        .all(|row| row.state == LocalFileState::Pending));
    two.quit().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_offline_instance_does_not_stop_the_other_account() {
    tokio::join!(
        trouble_stays_with_its_account(Trouble::Offline, false),
        trouble_stays_with_its_account(Trouble::Offline, true),
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_401_does_not_stop_the_other_account() {
    tokio::join!(
        trouble_stays_with_its_account(Trouble::SignInRequired, false),
        trouble_stays_with_its_account(Trouble::SignInRequired, true),
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_paused_account_does_not_stop_the_other() {
    tokio::join!(
        trouble_stays_with_its_account(Trouble::Paused, false),
        trouble_stays_with_its_account(Trouble::Paused, true),
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_late_start_asks_the_instance_what_it_allows_before_it_uploads() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let store = Arc::new(LockableStore::default());
    let load = |ai: Arc<FakeInstance>| {
        let (data_dir, credentials) = (data.clone(), store.clone());
        async move {
            Accounts::load(Shared {
                app_pool: db::open_app(&db::app_database_path(&data_dir))
                    .await
                    .unwrap(),
                data_dir,
                credentials,
                connector: Arc::new(Fakes {
                    ai,
                    ngx: Arc::new(FakeInstance::ngx(10)),
                }),
                hasher: Hasher::default(),
                events: Arc::new(|_, _| {}),
            })
            .await
            .unwrap()
        }
    };
    // Files wait while paused; the Instance has its Built-in Archive.
    let fake = Arc::new(FakeInstance::builtin());
    let accounts = load(fake.clone()).await;
    let refresh = SignInRefresh::PaperlessAi {
        client: fake.as_ref(),
        issued_key: false,
    };
    let runtime = sign_in(&accounts, InstanceKind::PaperlessAi, refresh).await;
    runtime.engine.pause().await.unwrap();
    let side = Side { runtime, fake };
    let scans = dir.path().join("scans");
    std::fs::create_dir(&scans).unwrap();
    write(&scans, "a.pdf");
    side.watch(&scans).await;
    wait_until("the scan", || async { side.rows().await.len() == 1 }).await;
    side.runtime.stop().await;
    accounts.shared.app_pool.close().await;

    // Meanwhile it switches to Companion Mode; the app starts while the keyring is locked.
    let switched = Arc::new(
        FakeInstance::builtin()
            .with_session_archive_mode(ArchiveMode::Paperless)
            .with_session_delay(Duration::from_millis(500)),
    );
    store.locked.store(true, Ordering::SeqCst);
    let accounts = load(switched.clone()).await;
    let runtime = accounts.runtimes().remove(0);
    runtime.engine.resume().await.unwrap();
    accounts.refresh_at_start();
    wait_until("the start without credentials", || async {
        runtime.start_due.load(Ordering::SeqCst)
    })
    .await;
    store.locked.store(false, Ordering::SeqCst);
    accounts.wake();
    wait_until("the check of the archive mode", || async {
        runtime.engine.wake();
        runtime.engine.status() == SyncStatus::CompanionMode
    })
    .await;
    assert_eq!(switched.call_count(CallKind::Upload), 0);
    runtime.stop().await;
    accounts.shared.app_pool.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_archive_mode_that_could_not_be_read_after_the_sign_in_is_asked_for_again() {
    let ai = FakeInstance::builtin().with_office_documents(true);
    // The sign-in's request and the runner's first one.
    for _ in 0..2 {
        ai.fail_next(CallKind::GetSession, InstanceError::Server { status: 502 });
    }
    let two = TwoAccounts::new(ai, FakeInstance::ngx(10)).await;
    wait_until("the state Offline", || async {
        two.ai.runtime.engine.status() == SyncStatus::Offline
    })
    .await;

    let folder = two.directory("private", 1);
    write(&folder, "letter.docx");
    two.ai.watch(&folder).await;
    two.ai.synchronized(2).await;
    assert_eq!(two.ai.filenames(), ["letter.docx", "private-00.pdf"]);
    wait_until("the state Synchronized", || async {
        two.ai.runtime.engine.status() == SyncStatus::Synchronized
    })
    .await;
    two.quit().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stopped_account_sends_nothing_more_and_lets_go_of_its_database() {
    let two = TwoAccounts::new(
        FakeInstance::builtin().with_upload_delay(Duration::from_millis(300)),
        FakeInstance::ngx(10),
    )
    .await;
    let shared = two.directory("shared", 20);
    two.ai.watch(&shared).await;
    two.ngx.watch(&shared).await;
    wait_until("an upload", || async {
        two.ai.runtime.engine.wake();
        two.ai.fake.call_count(CallKind::Upload) > 0
    })
    .await;

    two.ai.runtime.stop().await;
    let calls = two.ai.fake.calls();
    assert!(two.ai.fake.documents().len() < 20, "stopped halfway");
    let database = db::account_database_path(&two.dir.path().join("data"), two.ai.runtime.id);
    db::delete_files(&database).unwrap();

    // The other Account still scans, watches and uploads.
    write(&shared, "shared-20.pdf");
    two.ngx.synchronized(21).await;
    two.ai.runtime.engine.wake();
    two.ai.runtime.start_in_background();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(two.ai.fake.calls(), calls);
    assert!(!database.exists());
    two.quit().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn copied_watched_folders_keep_their_exclusions_and_become_independent() {
    let two = TwoAccounts::new(FakeInstance::builtin(), FakeInstance::ngx(10)).await;
    let (private, scans) = (two.directory("private", 3), two.directory("scans", 2));
    let (ai, ngx) = (&two.ai.runtime, &two.ngx.runtime);
    two.ai.watch(&private).await;
    two.ai.watch(&scans).await;
    let folders = folders_of(ai).await;
    let patterns = vec!["private-00.pdf".to_owned()];
    watched_folders::set_exclusion_patterns(&ai.pool, &ai.scans, folders[0].id, patterns.clone())
        .await
        .unwrap();
    watched_folders::tag::set(&ai.pool, folders[0].id, Some("Private"))
        .await
        .unwrap();
    two.ai.synchronized(4).await;
    assert!(two.ngx.fake.documents().is_empty(), "no Watched Folder yet");

    // One of them is there already, as after a second attempt.
    two.ngx.watch(&scans).await;
    ngx.copy_watched_folders(ai).await.unwrap();
    two.ngx.synchronized(4).await;
    ngx.copy_watched_folders(ai).await.unwrap();
    let copies = folders_of(ngx).await;
    assert_eq!(copies.len(), 2);
    assert_eq!(copies[1].path, folders[0].path);
    assert_eq!(copies[1].exclusion_patterns, patterns);
    assert_eq!(copies[1].tag.as_deref(), Some("Private"));
    let expected = [
        "private-01.pdf",
        "private-02.pdf",
        "scans-00.pdf",
        "scans-01.pdf",
    ];
    assert_eq!(two.ngx.filenames(), expected);

    // The copy is watched, and changing one list leaves the other.
    write(&private, "private-03.pdf");
    two.ngx.synchronized(5).await;
    watched_folders::remove(&ai.pool, &ai.cancellations, folders[0].id)
        .await
        .unwrap();
    assert_eq!(folders_of(ai).await.len(), 1);
    assert_eq!(folders_of(ngx).await, copies);
    two.quit().await;
}

async fn folders_of(runtime: &AccountRuntime) -> Vec<db::folders::WatchedFolder> {
    db::folders::get_folders(&runtime.pool).await.unwrap()
}
