//! End-to-end smoke test: the built GUI driven through WebDriver
//! (WebKitWebDriver, the driver `tauri-driver` hands Linux sessions to) opens
//! a library, searches it and opens a book in the reader.
//!
//! Ignored by default: it needs the GUI built with its front-end embedded,
//! WebKitWebDriver and an X display. `just gui-e2e` builds the binary and
//! runs this test under `xvfb-run`, on a virtual display.

use std::{
    fs,
    io::Write,
    net::TcpListener,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};
use exlibrust_core::{ImportOptions, Library, LibraryMode};
use serde_json::{Value, json};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

/// Key of an element reference in WebDriver answers.
const ELEMENT: &str = "element-6066-11e4-a52e-4f735466cecf";
/// How long a step may take before the test fails.
const PATIENCE: Duration = Duration::from_secs(20);
/// WebDriver's code of the Enter key.
const ENTER: &str = "\u{E007}";

const CONTAINER: &str = r#"<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#;

/// A temporary folder removed on drop.
struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.0) {
            eprintln!("cannot remove {}: {error}", self.0.display());
        }
    }
}

/// The WebDriver server, stopped on drop.
struct Driver {
    process: Child,
    url: String,
}

impl Drop for Driver {
    fn drop(&mut self) {
        if let Err(error) = self.process.kill().and_then(|()| self.process.wait()) {
            eprintln!("cannot stop WebKitWebDriver: {error}");
        }
    }
}

/// A WebDriver session: the application window.
struct Session {
    client: reqwest::Client,
    url: String,
}

impl Session {
    /// Sends a command of the session, returns its `value`.
    async fn command(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<Value>,
    ) -> Result<Value> {
        send(&self.client, method, &format!("{}{path}", self.url), body).await
    }

    /// The elements matching a CSS selector.
    async fn find_all(&self, selector: &str) -> Result<Vec<String>> {
        let found = self
            .command(
                reqwest::Method::POST,
                "/elements",
                Some(json!({"using": "css selector", "value": selector})),
            )
            .await?;
        found
            .as_array()
            .context("elements: not a list")?
            .iter()
            .map(|element| {
                element[ELEMENT]
                    .as_str()
                    .map(str::to_owned)
                    .context("elements: no reference")
            })
            .collect()
    }

    /// Runs a script in the page, returns its result.
    async fn script(&self, script: &str, args: Value) -> Result<Value> {
        self.command(
            reqwest::Method::POST,
            "/execute/sync",
            Some(json!({ "script": script, "args": args })),
        )
        .await
    }

    /// The texts of the elements matching a CSS selector (their content:
    /// WebDriver's rendered text depends on how the virtual display shows
    /// the window).
    async fn texts(&self, selector: &str) -> Result<Vec<String>> {
        let texts = self
            .script(
                "return Array.from(document.querySelectorAll(arguments[0]), (element) => element.textContent.trim());",
                json!([selector]),
            )
            .await?;
        Ok(serde_json::from_value(texts)?)
    }

    /// Clicks an element.
    async fn click(&self, element: &str) -> Result<()> {
        self.command(
            reqwest::Method::POST,
            &format!("/element/{element}/click"),
            Some(json!({})),
        )
        .await?;
        Ok(())
    }

    /// Types into an element.
    async fn type_into(&self, element: &str, text: &str) -> Result<()> {
        self.command(
            reqwest::Method::POST,
            &format!("/element/{element}/value"),
            Some(json!({ "text": text })),
        )
        .await?;
        Ok(())
    }

    /// Presses and releases a key where the focus is.
    async fn press(&self, key: &str) -> Result<()> {
        let actions = json!({"actions": [{
            "type": "key",
            "id": "keyboard",
            "actions": [{"type": "keyDown", "value": key}, {"type": "keyUp", "value": key}],
        }]});
        self.command(reqwest::Method::POST, "/actions", Some(actions))
            .await?;
        Ok(())
    }

    /// The text of the whole page, to say what the window showed.
    async fn page_text(&self) -> Result<String> {
        let text = self
            .script("return document.body.innerText;", json!([]))
            .await?;
        Ok(text.as_str().unwrap_or_default().to_owned())
    }

    /// Polls `check` until it gives a value, for at most [`PATIENCE`].
    async fn wait<T>(
        &self,
        what: &str,
        check: impl AsyncFn(&Self) -> Result<Option<T>>,
    ) -> Result<T> {
        let start = Instant::now();
        loop {
            if let Some(found) = check(self).await? {
                return Ok(found);
            }
            if start.elapsed() > PATIENCE {
                let shown = self
                    .page_text()
                    .await
                    .unwrap_or_else(|error| format!("({error:#})"));
                bail!("gave up waiting for {what}; the window shows:\n{shown}");
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
}

/// Sends a WebDriver request, returns the answer's `value`, or its error.
async fn send(
    client: &reqwest::Client,
    method: reqwest::Method,
    url: &str,
    body: Option<Value>,
) -> Result<Value> {
    let mut request = client.request(method.clone(), url);
    if let Some(body) = body {
        request = request.json(&body);
    }
    let answer: Value = request
        .send()
        .await
        .with_context(|| format!("{method} {url}"))?
        .json()
        .await
        .with_context(|| format!("{method} {url}: not JSON"))?;
    let value = answer["value"].clone();
    if let Some(error) = value["error"].as_str() {
        bail!("{method} {url}: {error}: {}", value["message"]);
    }
    Ok(value)
}

/// A port nobody listens on.
fn free_port() -> Result<u16> {
    Ok(TcpListener::bind("127.0.0.1:0")?.local_addr()?.port())
}

/// Starts WebKitWebDriver, the application's environment kept inside `home`
/// and on the X display only (never a Wayland session).
async fn start_driver(client: &reqwest::Client, home: &Path) -> Result<Driver> {
    if std::env::var_os("DISPLAY").is_none() {
        bail!("no X display: run this test through `just gui-e2e` (xvfb-run)");
    }
    let program =
        std::env::var("WEBKIT_WEBDRIVER").unwrap_or_else(|_| "WebKitWebDriver".to_owned());
    let port = free_port()?;
    let process = Command::new(&program)
        .arg(format!("--port={port}"))
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home.join("config"))
        .env("XDG_DATA_HOME", home.join("data"))
        .env("XDG_CACHE_HOME", home.join("cache"))
        .env("XDG_STATE_HOME", home.join("state"))
        .env("GDK_BACKEND", "x11")
        .env_remove("WAYLAND_DISPLAY")
        // What `tauri-driver` sets: the webview accepts automation.
        .env("TAURI_WEBVIEW_AUTOMATION", "true")
        // No session bus: the single-instance check never reaches a GUI
        // already running on the desktop (it launches normally without one).
        .env(
            "DBUS_SESSION_BUS_ADDRESS",
            format!("unix:path={}", home.join("no-bus").display()),
        )
        .env("NO_AT_BRIDGE", "1")
        .stdout(Stdio::null())
        .spawn()
        .with_context(|| format!("cannot start {program}"))?;
    let driver = Driver {
        process,
        url: format!("http://127.0.0.1:{port}"),
    };
    let start = Instant::now();
    loop {
        let status = send(
            client,
            reqwest::Method::GET,
            &format!("{}/status", driver.url),
            None,
        )
        .await;
        if status.is_ok_and(|status| status["ready"] == json!(true)) {
            return Ok(driver);
        }
        if start.elapsed() > PATIENCE {
            bail!("WebKitWebDriver did not start");
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// Opens the application in a new session.
async fn open_session(
    client: &reqwest::Client,
    driver: &Driver,
    binary: &Path,
    args: &[String],
) -> Result<Session> {
    let capabilities = json!({"capabilities": {"alwaysMatch": {
        "webkitgtk:browserOptions": {"binary": binary, "args": args},
    }}});
    let created = send(
        client,
        reqwest::Method::POST,
        &format!("{}/session", driver.url),
        Some(capabilities),
    )
    .await?;
    let id = created["sessionId"].as_str().context("no session id")?;
    Ok(Session {
        client: client.clone(),
        url: format!("{}/session/{id}", driver.url),
    })
}

/// A small EPUB titled `title`, whose one chapter says `text`.
fn write_epub(path: &Path, title: &str, text: &str) -> Result<()> {
    let package = format!(
        r#"<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="uid"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="uid">urn:uuid:{title}</dc:identifier><dc:title>{title}</dc:title><dc:creator>Someone</dc:creator><dc:language>en</dc:language></metadata><manifest><item id="one" href="one.xhtml" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="one"/></spine></package>"#
    );
    let chapter = format!(
        r#"<html xmlns="http://www.w3.org/1999/xhtml"><head><title>One</title></head><body><h1>One</h1><p>{text}</p></body></html>"#
    );
    let mut zip = ZipWriter::new(fs::File::create(path)?);
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    for (name, content) in [
        ("mimetype", "application/epub+zip"),
        ("META-INF/container.xml", CONTAINER),
        ("OEBPS/content.opf", &package),
        ("OEBPS/one.xhtml", &chapter),
    ] {
        zip.start_file(name, options)?;
        zip.write_all(content.as_bytes())?;
    }
    zip.finish()?;
    Ok(())
}

/// A managed library holding two EPUBs, and an offline configuration.
fn prepare(root: &Path) -> Result<(PathBuf, PathBuf)> {
    let sources = root.join("sources");
    fs::create_dir_all(&sources)?;
    fs::create_dir_all(root.join("home"))?;
    write_epub(&sources.join("dune.epub"), "Dune", "The spice must flow.")?;
    write_epub(
        &sources.join("emma.epub"),
        "Emma",
        "Handsome, clever, and rich.",
    )?;
    let library = root.join("library");
    let report = Library::create(&library, LibraryMode::Managed)?.import(
        &[sources],
        &ImportOptions::default(),
        &|_| {},
    )?;
    if !report.failures.is_empty() {
        bail!("import failures: {:?}", report.failures);
    }
    let config = root.join("config.toml");
    fs::write(&config, "[online]\noffline = true\n")?;
    Ok((config, library))
}

#[tokio::test]
#[ignore = "needs the built GUI, WebKitWebDriver and an X display: run `just gui-e2e`"]
async fn test_a_library_is_searched_and_a_book_opened_in_the_reader() -> Result<()> {
    let binary = PathBuf::from(std::env::var_os("EXLIBRUST_GUI_BINARY").context(
        "EXLIBRUST_GUI_BINARY: path of the GUI built with its front-end (`just gui-e2e`)",
    )?);
    let root = Folder(std::env::temp_dir().join(format!("exlibrust-e2e-{}", std::process::id())));
    if root.0.exists() {
        fs::remove_dir_all(&root.0)?;
    }
    let (config, library) = prepare(&root.0)?;
    // A step that hangs (the application not starting) fails instead.
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(60))
        .build()?;
    let driver = start_driver(&client, &root.0.join("home")).await?;
    let args = [
        "--config".to_owned(),
        config.display().to_string(),
        "--library".to_owned(),
        library.display().to_string(),
    ];
    let session = open_session(&client, &driver, &binary, &args).await?;
    let outcome = search_and_read(&session).await;
    // Closed whatever happened, so the application never outlives the test.
    let closed = session.command(reqwest::Method::DELETE, "", None).await;
    drop(driver);
    outcome.and(closed.map(drop))
}

/// The steps in the window: both books listed, a search keeps one, Enter
/// opens it in the reader.
async fn search_and_read(session: &Session) -> Result<()> {
    let titles = ".grid [role=option] > .title";
    session
        .wait("both books listed", async |session| {
            Ok((session.find_all(titles).await?.len() == 2).then_some(()))
        })
        .await?;
    let search = session
        .find_all("input[type=search]")
        .await?
        .into_iter()
        .next()
        .context("no search field")?;
    session.type_into(&search, "dune").await?;
    session
        .wait("the search to keep Dune alone", async |session| {
            Ok((session.texts(titles).await? == ["Dune"]).then_some(()))
        })
        .await?;

    let book = session
        .find_all(".grid [role=option]")
        .await?
        .into_iter()
        .next()
        .context("no book")?;
    session.click(&book).await?;
    session.press(ENTER).await?;
    session
        .wait("the chapter in the reader", async |session| {
            let pages = session.texts("main.page").await?;
            Ok(pages
                .iter()
                .any(|page| page.contains("The spice must flow."))
                .then_some(()))
        })
        .await?;
    Ok(())
}
