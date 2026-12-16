//! Disposable loopback fixture shared by execution and offline runtime tests.
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, SystemTime};
use surrealdb::{
    Surreal,
    engine::remote::ws::{Client, Ws},
    opt::auth::{Database, Root},
};
use tokio::time::{sleep, timeout};

const ROOT_PASSWORD: &str = "synthetic-execution-root";
const WORKER_PASSWORD: &str = "synthetic-execution-worker";
const NS: &str = "mira_execution_fixture";
pub(crate) const TIMEOUT: Duration = Duration::from_secs(5);
pub(crate) struct Server {
    binary: PathBuf,
    directory: PathBuf,
    address: String,
    process: Option<Child>,
}

impl Server {
    pub(crate) async fn new(binary: &Path) -> Self {
        let unique = SystemTime::UNIX_EPOCH.elapsed().unwrap().as_nanos();
        let directory =
            std::env::temp_dir().join(format!("mira-execution-{}-{unique}", std::process::id()));
        std::fs::create_dir(&directory).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap().to_string();
        drop(listener);
        let mut server = Self {
            binary: binary.to_owned(),
            directory,
            address,
            process: None,
        };
        server.start(true).await;
        server
    }

    pub(crate) async fn start(&mut self, initialize_root: bool) {
        let mut command = Command::new(&self.binary);
        command
            .current_dir(&self.directory)
            .env_clear()
            .env("SURREAL_TELEMETRY_PROVIDER", "none")
            .args(["start", "--bind", &self.address]);
        if initialize_root {
            command.args(["--user", "root", "--pass", ROOT_PASSWORD]);
        }
        self.process = Some(
            command
                .args([
                    "--deny-net",
                    "--deny-http=mcp",
                    "--deny-experimental=surrealism",
                    "--deny-funcs=string::html::sanitize",
                    "surrealkv://jobs?sync=every",
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .spawn()
                .unwrap(),
        );
        let started = timeout(TIMEOUT, async {
            loop {
                if let Some(status) = self.process.as_mut().unwrap().try_wait().unwrap() {
                    panic!("SurrealDB fixture exited early with {status}");
                }
                if std::net::TcpStream::connect(&self.address).is_ok() {
                    return;
                }
                sleep(Duration::from_millis(20)).await;
            }
        });
        started.await.expect("SurrealDB fixture never listened");
    }

    pub(crate) fn crash(&mut self) {
        let mut process = self.process.take().unwrap();
        process.kill().unwrap();
        assert!(!process.wait().unwrap().success());
    }

    pub(crate) async fn owner(&self) -> Surreal<Client> {
        let db = Surreal::new::<Ws>(self.address.as_str()).await.unwrap();
        db.signin(Root {
            username: "root".into(),
            password: ROOT_PASSWORD.into(),
        })
        .await
        .unwrap();
        db.use_ns(NS).use_db(NS).await.unwrap();
        db
    }

    pub(crate) async fn runtime(&self) -> Surreal<Client> {
        self.database_session(NS, "worker", WORKER_PASSWORD).await
    }

    pub(crate) async fn database_session(
        &self,
        database: &str,
        user: &str,
        password: &str,
    ) -> Surreal<Client> {
        let db = Surreal::new::<Ws>(self.address.as_str()).await.unwrap();
        db.signin(Database {
            namespace: NS.into(),
            database: database.into(),
            username: user.into(),
            password: password.into(),
        })
        .await
        .unwrap();
        db.use_ns(NS).use_db(database).await.unwrap();
        db
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        if let Some(mut process) = self.process.take() {
            let _ = process.kill();
            let _ = process.wait();
        }
        let _ = std::fs::remove_dir_all(&self.directory);
    }
}
