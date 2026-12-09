//! Hosted Ask layer integration tests (`hosted-ask-layer`), the controls HO-10 to HO-13 and HO-16 of ADR 0008.
//!
//! The tests read the Worker script, the panel files, the wrangler configuration and the workflow as text.
//! Node runs only in the deploy step, never here.

#![expect(
    clippy::disallowed_methods,
    reason = "Hosted Ask layer integration tests read deploy files"
)]

use std::path::PathBuf;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn read(rel: &str) -> String {
    let path = repo_root().join(rel);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

fn file_names(rel: &str) -> Vec<String> {
    let dir = repo_root().join(rel);
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("read_dir {}: {e}", dir.display()))
        .map(|e| {
            let entry = e.unwrap_or_else(|err| panic!("entry in {}: {err}", dir.display()));
            entry.file_name().to_string_lossy().into_owned()
        })
        .collect();
    names.sort();
    names
}

fn without_line_comments(content: &str) -> String {
    content
        .lines()
        .filter(|line| !line.trim().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n")
}

// ---- HO-10 Script scope -------------------------------------------------------------------------------------

fn check_script_scope(
    wrangler: &str,
    worker_dir: &[String],
    panel_dir: &[String],
) -> Result<(), String> {
    let stripped = without_line_comments(wrangler);

    if stripped.matches("\"main\"").count() != 1 {
        return Err("wrangler configuration must name exactly one `\"main\"`".to_string());
    }
    if !stripped.contains("\"main\": \"worker/index.js\"") {
        return Err(
            "wrangler configuration must contain `\"main\": \"worker/index.js\"`".to_string(),
        );
    }
    if !stripped.contains("\"binding\": \"ASSETS\"") {
        return Err("wrangler configuration must bind the assets as `ASSETS`".to_string());
    }
    if !stripped.contains("\"run_worker_first\"") || !stripped.contains("\"!/assets/*\"") {
        return Err(
            "wrangler configuration must limit `run_worker_first` and exclude `/assets/*`"
                .to_string(),
        );
    }
    if stripped.contains("\"workers_dev\": true") || !stripped.contains("\"workers_dev\": false") {
        return Err("wrangler configuration must set `\"workers_dev\": false`".to_string());
    }
    if stripped.contains("\"preview_urls\": true") || !stripped.contains("\"preview_urls\": false")
    {
        return Err("wrangler configuration must set `\"preview_urls\": false`".to_string());
    }
    for forbidden in ["\"routes\"", "\"route\"", "\"account_id\""] {
        if stripped.contains(forbidden) {
            return Err(format!(
                "wrangler configuration must not contain `{forbidden}`"
            ));
        }
    }
    if worker_dir
        != [
            "ask.js",
            "auth.js",
            "csv.js",
            "github.js",
            "index.js",
            "ptw.js",
            "ptw.test.mjs",
            "worker.test.mjs",
        ]
    {
        return Err(format!(
            "deploy/worker/ must hold the pinned worker modules alone, found {worker_dir:?}"
        ));
    }
    if panel_dir != ["ask.css", "ask.js"] {
        return Err(format!(
            "deploy/ask/ must hold ask.css and ask.js alone, found {panel_dir:?}"
        ));
    }
    Ok(())
}

// control: HO-10
#[test]
fn the_wrangler_config_names_one_script_and_stays_private() {
    let res = check_script_scope(
        &read("deploy/wrangler.jsonc"),
        &file_names("deploy/worker"),
        &file_names("deploy/ask"),
    );
    assert!(res.is_ok(), "script scope failed: {res:?}");
}

// control: HO-10
#[test]
fn a_second_script_another_main_or_an_open_route_is_refused() {
    let wrangler = read("deploy/wrangler.jsonc");
    let worker = file_names("deploy/worker");
    let panel = file_names("deploy/ask");

    let refuse = |planted: &str, workers: &[String], key: &str| {
        let err = check_script_scope(planted, workers, &panel).expect_err(key);
        assert!(err.contains(key), "expected `{key}` in: {err}");
    };

    // A second main key.
    let second_main = wrangler.replace(
        "\"compatibility_date\"",
        "\"main\": \"worker/other.js\",\n  \"compatibility_date\"",
    );
    assert_ne!(second_main, wrangler);
    refuse(&second_main, &worker, "\"main\"");
    // Another main path.
    let other_path = wrangler.replace("worker/index.js", "worker/other.js");
    assert_ne!(other_path, wrangler);
    refuse(&other_path, &worker, "worker/index.js");
    // No main at all.
    let no_main = wrangler.replace("\"main\": \"worker/index.js\",", "");
    assert_ne!(no_main, wrangler);
    refuse(&no_main, &worker, "\"main\"");
    // workers.dev enabled.
    let dev = wrangler.replace("\"workers_dev\": false", "\"workers_dev\": true");
    assert_ne!(dev, wrangler);
    refuse(&dev, &worker, "workers_dev");
    // Preview URLs enabled.
    let preview = wrangler.replace("\"preview_urls\": false", "\"preview_urls\": true");
    assert_ne!(preview, wrangler);
    refuse(&preview, &worker, "preview_urls");
    // A route and an account id.
    let route = wrangler.replace(
        "\"compatibility_date\"",
        "\"routes\": [{ \"pattern\": \"x.example.invalid/*\" }],\n  \"compatibility_date\"",
    );
    refuse(&route, &worker, "\"routes\"");
    let account = wrangler.replace(
        "\"compatibility_date\"",
        "\"account_id\": \"x\",\n  \"compatibility_date\"",
    );
    refuse(&account, &worker, "\"account_id\"");
    // The worker runs for every path.
    let everywhere = wrangler.replace("\"!/assets/*\", ", "");
    assert_ne!(everywhere, wrangler);
    refuse(&everywhere, &worker, "run_worker_first");
    // A second script file.
    let two = vec!["ask.js".to_string(), "second.js".to_string()];
    refuse(&wrangler, &two, "deploy/worker/");
}

// ---- HO-11 Same origin only ---------------------------------------------------------------------------------

/// The `HEADERS` constant of the Worker script, as (name, value) in order.
fn worker_headers(js: &str) -> Vec<(String, String)> {
    let Some(open) = js.find("const HEADERS = [") else {
        panic!("HEADERS constant")
    };
    let start = open + "const HEADERS = [".len();
    let Some(close) = js[start..].find("\n];") else {
        panic!("end of HEADERS")
    };
    let end = start + close;
    js[start..end]
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|l| {
            let inner = l
                .strip_prefix("[\"")
                .and_then(|r| r.strip_suffix("\"],"))
                .unwrap_or_else(|| panic!("HEADERS line shape: {l}"));
            let (name, value) = inner
                .split_once("\", \"")
                .unwrap_or_else(|| panic!("HEADERS pair: {l}"));
            (name.to_string(), value.to_string())
        })
        .collect()
}

fn headers_file(text: &str) -> Vec<(String, String)> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#') && *l != "/*")
        .map(|l| {
            let (name, value) = l
                .split_once(':')
                .unwrap_or_else(|| panic!("headers line: {l}"));
            (name.trim().to_string(), value.trim().to_string())
        })
        .collect()
}

fn has_ipv4_shape(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric()) {
            let mut j = i;
            let mut groups = 0;
            loop {
                let digits = bytes[j..].iter().take_while(|b| b.is_ascii_digit()).count();
                if digits == 0 || digits > 3 {
                    break;
                }
                groups += 1;
                j += digits;
                if groups < 4 && bytes.get(j) == Some(&b'.') {
                    j += 1;
                } else {
                    break;
                }
            }
            if groups == 4 {
                return true;
            }
        }
        i += 1;
    }
    false
}

fn check_same_origin(js: &str, headers_text: &str, csp_static: &str) -> Result<(), String> {
    // No absolute URL, host name or address.
    for needle in [
        "http:",
        "https:",
        "ws:",
        "wss:",
        "//",
        "localhost",
        ".com",
        ".net",
        ".org",
        ".dev",
        ".io",
        ".invalid",
    ] {
        let code: String = js
            .lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n");
        if needle == "//" {
            // A comment marker inside code is the only place `//` may appear; a URL needs `:`.
            continue;
        }
        if code.contains(needle) {
            return Err(format!("the script must not contain `{needle}` in code"));
        }
    }
    if js
        .lines()
        .filter(|l| !l.trim_start().starts_with("//"))
        .any(has_ipv4_shape)
    {
        return Err("the script must not contain an address".to_string());
    }
    if js.contains("://") {
        return Err("the script must not contain `://`".to_string());
    }

    // One outbound call, and its target is the secret.
    let outbound = js.matches("await fetch(").count();
    if outbound != 1 || !js.contains("await fetch(env.ASK_UPSTREAM, {") {
        return Err(
            "the script's only outbound call must be `await fetch(env.ASK_UPSTREAM, {`".to_string(),
        );
    }
    if js.matches("fetch(").count()
        != outbound
            + js.matches("env.ASSETS.fetch(").count()
            + js.matches("async fetch(request, env)").count()
    {
        return Err(
            "the script has a fetch call besides the one to ASK_UPSTREAM and the assets"
                .to_string(),
        );
    }

    // The constant equals deploy/_headers, line for line.
    if worker_headers(js) != headers_file(headers_text) {
        return Err("the script's HEADERS differ from deploy/_headers".to_string());
    }

    // The policy it writes differs from CSP_STATIC (plus frame-ancestors) in connect-src alone.
    let csp = worker_headers(js)
        .into_iter()
        .find(|(n, _)| n == "Content-Security-Policy")
        .map(|(_, v)| v)
        .ok_or("no Content-Security-Policy in HEADERS")?;
    if csp != format!("{csp_static}; frame-ancestors 'none'") {
        return Err("the script's policy must equal CSP_STATIC plus frame-ancestors".to_string());
    }
    let swap = "replace(\"connect-src 'none'\", \"connect-src 'self'\")";
    if js.matches(swap).count() != 2 {
        return Err("the script must change connect-src with exactly two `replace(\"connect-src 'none'\", \"connect-src 'self'\")` calls".to_string());
    }
    if js.matches("connect-src 'self'").count() != 2 {
        return Err("`connect-src 'self'` must appear only in the two replace calls".to_string());
    }
    let written = csp.replace("connect-src 'none'", "connect-src 'self'");
    if written.contains('*')
        || written.contains("http")
        || written.replace("connect-src 'self'", "connect-src 'none'") != csp
    {
        return Err(
            "the written policy differs from the static one beyond connect-src 'self'".to_string(),
        );
    }
    Ok(())
}

fn csp_static() -> String {
    let content = read("crates/fieldbook-render/src/csp.rs");
    let marker = "pub const CSP_STATIC: &str = \"";
    let Some(found) = content.find(marker) else {
        panic!("CSP_STATIC definition")
    };
    let rest = &content[found + marker.len()..];
    let Some(end) = rest.find("\";") else {
        panic!("end of CSP_STATIC")
    };
    rest[..end].to_string()
}

// control: HO-11
#[test]
fn the_worker_script_reaches_only_its_secret_and_writes_the_page_policy_plus_self() {
    let res = check_same_origin(
        &read("deploy/worker/ask.js"),
        &read("deploy/_headers"),
        &csp_static(),
    );
    assert!(res.is_ok(), "same origin only failed: {res:?}");
}

// control: HO-11
#[test]
fn a_planted_url_second_origin_or_changed_directive_is_refused() {
    let js = read("deploy/worker/ask.js");
    let headers = read("deploy/_headers");
    let csp = csp_static();

    let refuse = |planted: &str, headers_text: &str, why: &str| {
        let err = check_same_origin(planted, headers_text, &csp).expect_err(why);
        assert!(!err.is_empty(), "{why}");
    };

    // A literal absolute URL in code.
    refuse(
        &format!("{js}\nconst X = \"https://x.example.invalid/a\";\n"),
        &headers,
        "https literal",
    );
    refuse(
        &format!("{js}\nconst X = \"10.1.2.3\";\n"),
        &headers,
        "address",
    );
    // A second outbound call.
    refuse(
        &format!("{js}\nawait fetch(url);\n"),
        &headers,
        "second fetch",
    );
    // The call's target no longer the secret.
    refuse(
        &js.replace(
            "await fetch(env.ASK_UPSTREAM, {",
            "await fetch(\"/other\", {",
        ),
        &headers,
        "other target",
    );
    // A wildcard or a second origin in the policy (script and headers file stay equal, so the pin on CSP_STATIC fires).
    let wide_js = js.replace(
        "connect-src 'none'; form-action",
        "connect-src 'none' *; form-action",
    );
    let wide_headers = headers.replace(
        "connect-src 'none'; form-action",
        "connect-src 'none' *; form-action",
    );
    assert_ne!(wide_headers, headers);
    refuse(&wide_js, &wide_headers, "wildcard");
    // Any other changed directive.
    let other_js = js.replace("script-src 'self'", "script-src 'self' 'unsafe-inline'");
    let other_headers = headers.replace("script-src 'self'", "script-src 'self' 'unsafe-inline'");
    assert_ne!(other_js, js);
    refuse(&other_js, &other_headers, "directive");
    // The constant drifting from the header file.
    refuse(
        &js.replace("max-age=31536000", "max-age=1"),
        &headers,
        "drift",
    );
    // The swap widened beyond 'self'.
    refuse(
        &js.replace("\"connect-src 'self'\")", "\"connect-src 'self' *\")"),
        &headers,
        "wide swap",
    );
}

// ---- HO-12 Off is static ------------------------------------------------------------------------------------

fn check_off_is_static(js: &str) -> Result<(), String> {
    let enabled = js
        .find("function askEnabled(env) {")
        .ok_or("missing the askEnabled function")?;
    let body_end = enabled + js[enabled..].find("\n}\n").ok_or("askEnabled has no end")?;
    let body = &js[enabled..body_end];
    for secret in [
        "env.ASK_UPSTREAM",
        "env.ASK_CLIENT_ID",
        "env.ASK_CLIENT_SECRET",
    ] {
        if !body.contains(secret) {
            return Err(format!("askEnabled must test {secret}"));
        }
    }
    if body.matches("&&").count() != 2 || body.contains("||") {
        return Err("askEnabled must require all three secrets".to_string());
    }

    let guard = js
        .find("if (!askEnabled(env)) {")
        .ok_or("missing the `if (!askEnabled(env))` guard")?;
    let block_end = guard
        + js[guard..]
            .find("\n    }\n")
            .ok_or("the guard has no end")?;
    let block = &js[guard..block_end];
    if !block.contains("if (url.pathname === \"/api/ask\") {")
        || !block.contains("return reply(404,")
    {
        return Err("with a secret missing POST /api/ask must answer 404".to_string());
    }
    if !block.contains("return env.ASSETS.fetch(request);") {
        return Err(
            "with a secret missing every other request must go to the assets untouched".to_string(),
        );
    }
    for later in ["handleAsk(request", "withPanel(response)"] {
        let at = js
            .rfind(later)
            .ok_or_else(|| format!("missing `{later}`"))?;
        if at < guard {
            return Err(format!("`{later}` must come after the guard"));
        }
    }
    let first_use = js
        .find("return handleAsk(request")
        .ok_or("missing the ask route")?;
    if first_use < guard {
        return Err("the ask route must come after the guard".to_string());
    }
    Ok(())
}

// control: HO-12
#[test]
fn with_a_secret_missing_the_script_only_forwards_and_answers_404_on_ask() {
    let res = check_off_is_static(&read("deploy/worker/ask.js"));
    assert!(res.is_ok(), "off is static failed: {res:?}");
}

// control: HO-12
#[test]
fn a_removed_or_weakened_guard_is_refused() {
    let js = read("deploy/worker/ask.js");
    let refuse = |planted: String, why: &str| {
        assert_ne!(planted, js, "{why}: the plant must change the script");
        assert!(
            check_off_is_static(&planted).is_err(),
            "{why} must be refused"
        );
    };
    refuse(
        js.replace("if (!askEnabled(env)) {", "if (false) {"),
        "guard removed",
    );
    refuse(
        js.replace("env.ASK_CLIENT_ID && ", ""),
        "one secret dropped",
    );
    refuse(
        js.replace("env.ASK_CLIENT_SECRET)", "env.ASK_CLIENT_SECRET || true)"),
        "any secret enough",
    );
    refuse(
        js.replace("return reply(404,", "return reply(200,"),
        "404 changed",
    );
    refuse(
        js.replacen(
            "return env.ASSETS.fetch(request);",
            "return withPanel(await env.ASSETS.fetch(request));",
            1,
        ),
        "forward changed",
    );
}

// ---- HO-13 Gate on Ask --------------------------------------------------------------------------------------

fn check_ask_gate(workflow: &str) -> Result<(), String> {
    let probes: Vec<&str> = workflow
        .lines()
        .filter(|l| l.contains("check-login-gate.sh"))
        .collect();
    if probes.len() != 2 {
        return Err(format!("expected two gate probes, found {}", probes.len()));
    }
    for probe in probes {
        if !probe.trim_end().ends_with(" POST:/api/ask") {
            return Err(format!(
                "the gate probe must end with `POST:/api/ask`: {probe}"
            ));
        }
    }
    if !workflow.contains("cp deploy/ask/ask.js deploy/ask/ask.css out/hosted/_ask/") {
        return Err(
            "the workflow must stage deploy/ask/ask.js and ask.css into out/hosted/_ask/"
                .to_string(),
        );
    }
    Ok(())
}

// control: HO-13
#[test]
fn both_gate_probes_include_the_ask_post_and_the_panel_files_are_staged() {
    let res = check_ask_gate(&read(".github/workflows/hosted.yml"));
    assert!(res.is_ok(), "gate on ask failed: {res:?}");
    let script = read("deploy/check-login-gate.sh");
    assert!(script.contains("POST:*)") && script.contains("--request POST"));
}

// control: HO-13
#[test]
fn a_probe_without_the_ask_post_or_unstaged_panel_files_are_refused() {
    let yml = read(".github/workflows/hosted.yml");
    let before = yml.replacen(
        " / /index.html /assets/app.css /api/state POST:/api/ask",
        " / /index.html /assets/app.css /api/state",
        1,
    );
    assert_ne!(before, yml);
    assert!(check_ask_gate(&before).is_err());
    let after = yml.replace(" POST:/api/ask\n", "\n");
    assert!(check_ask_gate(&after).is_err());
    let unstaged = yml.replace(
        "cp deploy/ask/ask.js deploy/ask/ask.css out/hosted/_ask/",
        "true",
    );
    assert_ne!(unstaged, yml);
    assert!(check_ask_gate(&unstaged).is_err());
    let removed = yml
        .lines()
        .filter(|l| !l.contains("check-login-gate.sh"))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(check_ask_gate(&removed).is_err());
}

// ---- HO-16 Panel line ---------------------------------------------------------------------------------------

fn check_panel(js: &str, css: &str) -> Result<(), String> {
    if !js.contains("Public library only. Do not enter company information.") {
        return Err(
            "the panel must say `Public library only. Do not enter company information.`"
                .to_string(),
        );
    }
    if !js.contains("Ask is not available right now.") {
        return Err("the panel must say `Ask is not available right now.`".to_string());
    }
    for text in [js, css] {
        let lower = text.to_ascii_lowercase();
        for word in ["verif", "checked", "approv"] {
            if lower.contains(word) {
                return Err(format!("the panel must not call an answer {word}"));
            }
        }
        for needle in ["http:", "https:", "//cdn", "@import", "url("] {
            if lower.contains(needle) {
                return Err(format!(
                    "the panel must hold no external reference: `{needle}`"
                ));
            }
        }
    }
    for needle in [
        "style=\"",
        "style='",
        "setAttribute(\"style\"",
        "eval(",
        "new Function",
    ] {
        if js.contains(needle) {
            return Err(format!(
                "the panel must not use `{needle}` under the page policy"
            ));
        }
    }
    Ok(())
}

// control: HO-16
#[test]
fn the_panel_holds_the_public_library_line_and_no_claim_of_checking() {
    let res = check_panel(&read("deploy/ask/ask.js"), &read("deploy/ask/ask.css"));
    assert!(res.is_ok(), "panel line failed: {res:?}");
}

// control: HO-16
#[test]
fn a_removed_line_or_a_claim_of_verification_is_refused() {
    let js = read("deploy/ask/ask.js");
    let css = read("deploy/ask/ask.css");
    let line = "Public library only. Do not enter company information.";
    let removed = js.replace(line, "");
    assert_ne!(removed, js);
    assert!(check_panel(&removed, &css).is_err());
    let no_unavailable = js.replace("Ask is not available right now.", "Try later.");
    assert_ne!(no_unavailable, js);
    assert!(check_panel(&no_unavailable, &css).is_err());
    for planted in [
        "Verified answer",
        "Answer checked",
        "Approved by the library",
    ] {
        let bad = format!("{js}\nvar T = \"{planted}\";\n");
        assert!(check_panel(&bad, &css).is_err(), "{planted}");
    }
    assert!(
        check_panel(
            &format!("{js}\nvar U = \"https://x.example.invalid/\";\n"),
            &css
        )
        .is_err()
    );
    assert!(check_panel(&format!("{js}\nvar S = '<p style=\"color:red\">';\n"), &css).is_err());
    assert!(check_panel(&js, &format!("{css}\n.x {{ background: url(a.png); }}\n")).is_err());
}
