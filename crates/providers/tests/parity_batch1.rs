//! Local program discovery and plan readings with synthetic private fixtures.

use chausar_kernel::testkit::{kernel, owner};
use chausar_providers::acp::catalog;
use chausar_providers::backend::{Found, Health, Limit};
use chausar_providers::manage::{ProviderKind, Providers};
use chausar_providers::models::Kind;
use chausar_providers::testkit::{Account, Scripted};
use serde_json::json;

#[tokio::test]
async fn program_inventory_does_not_import_accounts() {
    let k = kernel(vec![Box::new(Providers::known(&["codex", "claude"]))]).await;
    let ctx = owner(&k);

    let managed = ctx.call("providers.managed_programs", json!({})).await.unwrap();
    let arr = managed.as_array().unwrap();
    let codex_row = arr.iter().find(|r| r["id"] == "codex").unwrap();
    let opencode_row = arr.iter().find(|r| r["id"] == "opencode").unwrap();
    assert_eq!(
        codex_row["managed_downloads_supported"],
        cfg!(all(target_os = "macos", any(target_arch = "aarch64", target_arch = "x86_64")))
    );
    assert_eq!(
        opencode_row["managed_downloads_supported"],
        cfg!(all(target_os = "macos", any(target_arch = "aarch64", target_arch = "x86_64")))
    );

    // No credentials copied into CHAUSAR_HOME or DB.
    assert!(!k.home().root().join("programs/codex/home/auth.json").exists());
    let db_bytes = std::fs::read(k.home().root().join("chausar.db")).unwrap_or_default();
    assert!(!db_bytes.windows(b"refresh_token".len()).any(|w| w == b"refresh_token"));
}

#[tokio::test]
async fn verified_api_providers_deepseek_inception_and_openrouter_registered() {
    // OB-providers-008
    let k = kernel(vec![Box::new(Providers::default())]).await;
    let ctx = owner(&k);
    let list = ctx.call("providers.list", json!({})).await.unwrap();
    let ids: Vec<&str> = list.as_array().unwrap().iter().filter_map(|p| p["id"].as_str()).collect();
    for expected in ["deepseek", "inception", "openrouter", "openai", "anthropic", "gemini"] {
        assert!(ids.contains(&expected), "missing built-in API provider {expected}");
    }
    assert_eq!(Kind::DeepSeek.address(), "https://api.deepseek.com/v1");
    assert_eq!(Kind::Inception.address(), "https://api.inceptionlabs.ai/v1");
    assert!(Kind::DeepSeek.key_page().is_some());
    assert!(Kind::Inception.key_page().is_some());
}

#[tokio::test]
async fn acp_program_scan_path_overrides_and_free_models_metadata() {
    // OB-providers-003, 004, 005, 006, 010, 011
    let k = kernel(vec![Box::new(Providers::default())]).await;
    let ctx = owner(&k);
    let scanned = ctx.call("providers.scan_acp_agents", json!({})).await.unwrap();
    let arr = scanned.as_array().unwrap();
    for id in
        ["cursor", "cline", "kimi", "devin", "copilot", "vibe", "grok", "antigravity", "hermes", "opencode"]
    {
        let row = arr.iter().find(|r| r["id"] == id).unwrap();
        assert!(row["path_env"].as_str().unwrap().starts_with("CHAUSAR_"), "missing path_env for {id}");
    }
    assert!(catalog::known().iter().any(|p| p.id == "opencode" && p.free_models));
}

#[tokio::test]
async fn hermes_environment_inspection_reads_soul_memories_skills_without_copying() {
    // OB-providers-007
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join("SOUL.md"), "# Owner Soul\nBe concise.\n").unwrap();
    std::fs::create_dir_all(tmp.path().join("memories")).unwrap();
    std::fs::write(tmp.path().join("memories/clients.md"), "Client notes").unwrap();
    std::fs::create_dir_all(tmp.path().join("skills/gst-filing")).unwrap();
    std::fs::create_dir_all(tmp.path().join("skills/invoice-check")).unwrap();
    std::fs::write(
        tmp.path().join("providers.json"),
        r#"{"providers":{"openai":{"enabled":true,"api_key":"sk-never-read"},"anthropic":{"enabled":true}}}"#,
    )
    .unwrap();

    let env =
        serde_json::to_value(chausar_providers::acp::hermes::inspect_environment(Some(tmp.path()))).unwrap();
    assert_eq!(env["exists"], true);
    assert_eq!(env["has_soul_md"], true);
    assert_eq!(env["memory_files"], 1);
    assert_eq!(env["skills"], json!(["gst-filing", "invoice-check"]));
    assert!(env.get("providers").is_none());
    assert!(!serde_json::to_string(&env).unwrap().contains("sk-never-read"));
}

#[tokio::test]
async fn backend_driven_plan_usage_is_private_to_the_local_owner() {
    // OB-providers-014, OB-providers-015
    let mut exhausted_health = Health::new(Found::Proven);
    exhausted_health.account = Some("owner@example.com".into());
    exhausted_health.limits = vec![
        Limit {
            name: "5-hour window".into(),
            used_percent: 100.0,
            credits_available: Some(false),
            window_minutes: Some(300),
            resets_at: None,
        },
        Limit {
            name: "Weekly window".into(),
            used_percent: 42.0,
            credits_available: None,
            window_minutes: Some(10_080),
            resets_at: None,
        },
    ];
    let acct = Account::new(Scripted::new(vec![]), exhausted_health);

    let k = kernel(vec![Box::new(Providers::only(vec![(
        "claude",
        "Claude Code",
        ProviderKind::Program,
        acct.clone(),
    )]))])
    .await;
    let ctx = owner(&k);

    // Refresh reads strictly from the real registered backend (no caller-supplied numbers).
    let ring = ctx.call("providers.refresh_plan_usage", json!({"id": "claude"})).await.unwrap();
    assert_eq!(ring["exhausted"], true);
    assert_eq!(ring["five_hour"]["used_percent"], 100.0);
    assert_eq!(ring["weekly"]["used_percent"], 42.0);
    assert!(ctx.clone().with_paired(true).call("providers.plan_usage", json!({})).await.is_err());
    assert!(ctx.clone().with_local_script().call("providers.scan_acp_agents", json!({})).await.is_err());
}
