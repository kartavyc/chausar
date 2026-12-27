//! The owner's setting reaches a managed Chrome profile on restart. The only network
//! endpoint is a loopback proxy that also serves the fixture and refuses other requests.
use axum::{Router, extract::Request, http::StatusCode, response::Html};
use chausar_browser::{BrowserModule, chrome, hub::Hub, page};
use chausar_files::FilesModule;
use chausar_kernel::{Ctx, testkit};
use serde_json::{Value, json};

async fn read_languages(owner: &Ctx, hub: &Hub, profile: &str) -> Value {
    let tab = owner
        .call("browser.open", json!({"url":"http://language.localhost/language","profile":profile}))
        .await
        .unwrap();
    let live = hub.live(tab["id"].as_str().unwrap()).unwrap();
    page::eval(
        &live,
        r#"({
            header: document.querySelector("main").textContent,
            preferred: navigator.language,
            languages: navigator.languages,
            format: Intl.DateTimeFormat().resolvedOptions().locale,
            cookie: document.cookie,
        })"#,
    )
    .await
    .unwrap()
}

fn first_header(page: &Value) -> &str {
    page["header"].as_str().unwrap().split(',').next().unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn managed_browser_uses_and_clears_the_owners_language_choice() {
    if chrome::find().is_none() {
        eprintln!("SKIPPED: no Chrome or Chromium on this computer");
        return;
    }
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let proxy = format!("http://{}", listener.local_addr().unwrap());
    let (private_language, mut private_request) = tokio::sync::watch::channel(None);
    let fixture = Router::new().fallback(async move |req: Request| {
        if req.uri().host() != Some("language.localhost") || req.uri().path() != "/language" {
            return Err(StatusCode::FORBIDDEN);
        }
        let language = req.headers().get("accept-language").and_then(|v| v.to_str().ok()).unwrap_or("");
        if req.uri().query() == Some("private") {
            private_language.send_replace(Some(language.to_owned()));
        }
        Ok((
            [("set-cookie", "fixture=kept; Max-Age=3600; Path=/"), ("cache-control", "no-store")],
            Html(format!("<title>Language fixture</title><main>{language}</main>")),
        ))
    });
    let serve = tokio::spawn(async move { axum::serve(listener, fixture).await.unwrap() });
    let k = testkit::kernel(vec![Box::new(FilesModule::default()), Box::new(BrowserModule)]).await;
    let hub = Hub::of(&k).unwrap();
    let owner = testkit::owner(&k);
    let key = "browser.language";
    let result =
        owner.call("browser.profile_network", json!({"name":"Language test","proxy":proxy})).await.unwrap();
    let profile = result["id"].as_str().unwrap();
    let baseline = read_languages(&owner, &hub, profile).await;
    for (choice, preferred) in [("hi", "hi"), ("en", "en-US"), ("system", "")] {
        owner.call("settings.set", json!({"key":key,"value":choice})).await.unwrap();
        assert_eq!(owner.call("settings.get", json!({"key":key})).await.unwrap(), choice);
        if choice == "hi" {
            assert_eq!(read_languages(&owner, &hub, profile).await, baseline);
            if cfg!(unix) {
                let tab = owner
                    .call(
                        "browser.private_open",
                        json!({"url":"http://language.localhost/language?private","profile":profile}),
                    )
                    .await
                    .unwrap();
                let seen = tokio::time::timeout(
                    std::time::Duration::from_secs(5),
                    private_request.wait_for(Option::is_some),
                )
                .await
                .unwrap()
                .unwrap()
                .clone()
                .unwrap();
                assert_eq!(seen.split([',', '-']).next(), Some("hi"));
                owner.call("browser.private_close", tab).await.unwrap();
            }
        }
        hub.stop_profile(profile).await;
        let page = read_languages(&owner, &hub, profile).await;
        assert_eq!(page["cookie"], "fixture=kept");
        if choice == "system" {
            assert_eq!(page, baseline);
        } else {
            assert_eq!(first_header(&page), preferred);
            assert_eq!(page["preferred"], preferred);
            assert_eq!(page["languages"][0], preferred);
            #[cfg(target_os = "macos")]
            assert_eq!(page["format"], preferred);
        }
    }
    hub.stop_all().await;
    k.shutdown().await;
    serve.abort();
    let root = k.home().root().to_path_buf();
    drop(owner);
    drop(k);
    std::fs::remove_dir_all(root).unwrap();
}
