//! Drive only the instance started by this command. Executed through Relax JIT.
use makepad_remote::{app, Client};
use std::{
    env, fs,
    io::{BufRead, Write},
    path::Path,
    process::{Child, Command, Stdio},
    thread::sleep,
    time::{Duration, Instant},
};

fn valid_frame(file: &Path) -> bool {
    fs::read(file).is_ok_and(|data| data.len() >= 33 && data.starts_with(b"\x89PNG\r\n\x1a\n"))
}

fn connect(child: &mut Child) -> Result<Client, String> {
    let start = Instant::now();
    let deadline = start + Duration::from_secs(120);
    let pid = child.id().to_string();
    let mut attempt = 0;
    loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            return Err(format!("Studio exited during startup ({status})"));
        }
        match Client::connect(&pid) {
            Ok(client) => {
                // Relax registers its control socket before Makepad starts. Wait until
                // the actual Studio window is producing frames before delivering input.
                // Glyphs and the first HAL grab can take longer than 10 seconds
                // on a busy host. Keep the overall deadline and never accept an
                // earlier launch's grab as proof of this window being ready.
                let budget = deadline.saturating_duration_since(Instant::now());
                if budget.is_zero() {
                    client.close();
                    return Err("Studio startup deadline exceeded".into());
                }
                client.set_timeout(Some(budget.min(Duration::from_secs(60))));
                attempt += 1;
                let probe = env::temp_dir().join(format!("ready-{pid}-{attempt}.png"));
                if probe.symlink_metadata().is_ok() {
                    return Err(format!(
                        "Unexpected existing startup probe {}",
                        probe.display()
                    ));
                }
                let args = vec![
                    "grab".to_string(),
                    format!("out={}", probe.display()),
                    "scale=0.25".to_string(),
                ];
                let mut reply = String::new();
                let ready = app::run(&client, &args, &mut |s| {
                    reply = s.to_string();
                    true
                });
                if matches!(ready, Ok(false)) && !reply.contains("\"err\"") && valid_frame(&probe) {
                    let _ = fs::remove_file(&probe);
                    println!(
                        "[studio-first-frame] {:.3} s",
                        start.elapsed().as_secs_f64()
                    );
                    client.set_timeout(Some(Duration::from_secs(60)));
                    return Ok(client);
                }
                client.close();
                if Instant::now() > deadline {
                    return Err(format!("Studio did not produce a frame ({reply})"));
                }
                sleep(Duration::from_millis(350));
            }
            Err(e) if Instant::now() > deadline => {
                return Err(format!("Studio did not connect ({e:?})"))
            }
            _ => sleep(Duration::from_millis(150)),
        }
    }
}

// Paths are relative to the private workspace. A '*' matches one
// published directory entry. Skip symlinks and hidden staging areas.
fn present(root: &Path, components: &[&str]) -> bool {
    if components.is_empty() {
        return root.is_file();
    }
    let (prefix, suffix) = components[0].split_once('*').unwrap_or((components[0], ""));
    let Ok(entries) = root.read_dir() else {
        return false;
    };
    entries.flatten().any(|entry| {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let matched = if components[0].contains('*') {
            (!name.starts_with('.') || prefix.starts_with('.'))
                && name.len() >= prefix.len() + suffix.len()
                && name.starts_with(prefix)
                && name.ends_with(suffix)
        } else {
            name == components[0]
        };
        matched
            && entry.file_type().is_ok_and(|ty| !ty.is_symlink())
            && present(&entry.path(), &components[1..])
    })
}

fn require_running(child: &mut Child, action: &str) -> Result<(), String> {
    if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
        return Err(format!(
            "Studio exited with {status} while waiting for {action}"
        ));
    }
    Ok(())
}

fn controls(child: &mut Child) -> Result<serde_json::Value, String> {
    controls_with_mode(child, false)
}

fn controls_with_mode(child: &mut Child, with_3d: bool) -> Result<serde_json::Value, String> {
    let dir = std::path::PathBuf::from(
        env::var_os("SOLID_CAPTURE_ROOT").ok_or("Missing capture directory")?,
    );
    let file = dir.join("inspected.json");
    if file.is_file() {
        fs::remove_file(&file).map_err(|e| e.to_string())?;
    }
    fs::write(dir.join("inspect.request"), if with_3d { b"3d".as_slice() } else { b"".as_slice() })
        .map_err(|e| e.to_string())?;
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        require_running(child, "visible controls")?;
        if file.is_file() {
            let bytes = fs::read(&file).map_err(|e| e.to_string())?;
            let rows: serde_json::Value =
                serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
            if rows.as_array().is_none_or(|v| v.is_empty()) {
                return Err("No visible controls".into());
            }
            return Ok(rows);
        }
        if Instant::now() > deadline {
            return Err("Studio did not report its visible controls".into());
        }
        sleep(Duration::from_millis(20));
    }
}

fn send_args(client: &Client, args: &[String]) -> Result<String, String> {
    let mut reply = String::new();
    let mut received = false;
    let failed = app::run(client, args, &mut |s| {
        reply = s.to_string();
        received = true;
        true
    })
    .map_err(|e| format!("remote call failed ({e:?})"))?;
    if failed || !received {
        return Err(format!("Studio did not acknowledge {:?} ({reply})", args));
    }
    Ok(reply)
}

fn read_scene_state(child: &mut Child, with_3d: bool) -> Result<serde_json::Value, String> {
    let _ = controls_with_mode(child, with_3d)?;
    let dir = std::path::PathBuf::from(
        env::var_os("SOLID_CAPTURE_ROOT").ok_or("Missing capture directory")?,
    );
    let bytes = fs::read(dir.join("scene_state.json")).map_err(|e| e.to_string())?;
    serde_json::from_slice(&bytes).map_err(|e| e.to_string())
}

fn find_widget_center(
    child: &mut Child,
    id: &str,
    expect_disabled: bool,
    timeout_secs: u64,
) -> Result<(f64, f64), String> {
    let deadline = Instant::now() + Duration::from_secs(timeout_secs);
    loop {
        let tree = controls(child)?;
        let mut matches = tree.as_array().unwrap().iter().filter(|w| w["id"] == id);
        if let Some(row) = matches.next() {
            if matches.next().is_some() {
                return Err(format!("Ambiguous control {id}"));
            }
            if row["disabled"] != expect_disabled {
                return Err(format!(
                    "Control {id} should have disabled={expect_disabled}"
                ));
            }
            let [x, y, w, h]: [f64; 4] =
                serde_json::from_value(row["bounds"].clone()).map_err(|e| e.to_string())?;
            if !(x >= 0. && y >= 0. && w > 1. && h > 1.) {
                return Err(format!("Empty control {id}"));
            }
            return Ok((x + w / 2., y + h / 2.));
        }
        if Instant::now() > deadline {
            return Err(format!("No visible control {id}"));
        }
        sleep(Duration::from_millis(80));
    }
}

fn find_3d_part_center(child: &mut Child, part_id: &str) -> Result<(f64, f64, bool), String> {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let scene = read_scene_state(child, true)?;
        if let Some(parts) = scene["parts_3d"].as_array() {
            if let Some(p) = parts.iter().find(|p| p["part_id"] == part_id) {
                if p["hittable"].as_bool() == Some(true) {
                    let x = p["x"].as_f64().unwrap_or(-1.0);
                    let y = p["y"].as_f64().unwrap_or(-1.0);
                    let ghosted = p["ghosted"].as_bool().unwrap_or(false);
                    if x >= 0.0 && y >= 0.0 {
                        return Ok((x, y, ghosted));
                    }
                }
            }
        }
        if Instant::now() > deadline {
            return Err(format!("3D part {part_id} is not hittable in current viewport"));
        }
        sleep(Duration::from_millis(90));
    }
}

fn perform_click(client: &Client, x: f64, y: f64, dbl: bool) -> Result<(), String> {
    if dbl {
        let first = vec![
            "click".into(),
            format!("x={x:.2}"),
            format!("y={y:.2}"),
            "wait=0".into(),
        ];
        send_args(client, &first)?;
        sleep(Duration::from_millis(70));
    }
    let final_click = vec![
        "click".into(),
        format!("x={x:.2}"),
        format!("y={y:.2}"),
        "wait=1".into(),
    ];
    send_args(client, &final_click)?;
    Ok(())
}

fn collect_new_events(log: &Path, offset: &mut usize) -> Vec<String> {
    let Ok(text) = fs::read_to_string(log) else {
        return Vec::new();
    };
    let all: Vec<String> = text
        .lines()
        .filter_map(|l| l.strip_prefix("[studio-control] ").map(str::to_owned))
        .collect();
    if *offset >= all.len() {
        return Vec::new();
    }
    let slice = all[*offset..].to_vec();
    *offset = all.len();
    slice
}

fn drive_interactive(
    child: &mut Child,
    client: &Client,
    out: &Path,
    workspace: &str,
) -> Result<(), String> {
    let root = env::var("SOLID_CAPTURE_ROOT").map_err(|e| e.to_string())?;
    let log = Path::new(&root).join("logs/studio.log");
    let mut event_offset = 0usize;
    let mut seen_ready = std::collections::HashMap::<String, usize>::new();
    let ready_msg = serde_json::json!({
        "capture_root": root,
        "out": out.display().to_string(),
        "workspace": workspace,
    });
    println!("[interactive-ready] {ready_msg}");
    let _ = std::io::stdout().flush();

    let stdin = std::io::stdin();
    for line_res in stdin.lock().lines() {
        let raw = line_res.map_err(|e| e.to_string())?;
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line == "quit" {
            println!("[reply] {{\"ok\":true,\"quit\":true}}");
            let _ = std::io::stdout().flush();
            break;
        }
        let outcome: Result<serde_json::Value, String> = (|| {
            require_running(child, line)?;
            if line == "inspect" || line == "inspect-3d" {
                let _ = controls_with_mode(child, line == "inspect-3d")?;
                let dir = Path::new(&root);
                let new_events = collect_new_events(&log, &mut event_offset);
                return Ok(serde_json::json!({
                    "ok": true,
                    "ui": dir.join("inspected.json").display().to_string(),
                    "scene": dir.join("scene_state.json").display().to_string(),
                    "events": new_events,
                }));
            }
            if line == "wait-zoom" {
                let deadline = Instant::now() + Duration::from_secs(30);
                let mut settle_deadline: Option<Instant> = None;
                loop {
                    let s = read_scene_state(child, false)?;
                    let busy = s["zoom_busy"].as_bool() == Some(true);
                    let settled = s["zoom_settled"].as_bool() != Some(false);
                    if !busy {
                        if settled
                            || settle_deadline.is_some_and(|d| Instant::now() > d)
                        {
                            let new_events = collect_new_events(&log, &mut event_offset);
                            return Ok(serde_json::json!({"ok": true, "scene": s, "events": new_events}));
                        }
                        settle_deadline.get_or_insert_with(|| Instant::now() + Duration::from_secs(3));
                        let _ = send_args(client, &["settled".into()]);
                    }
                    if Instant::now() > deadline {
                        return Err("Timed out waiting for zoom_busy=false".into());
                    }
                    sleep(Duration::from_millis(60));
                }
            }
            if let Some(ms) = line.strip_prefix('~') {
                let value = ms.trim().parse::<u64>().map_err(|_| format!("Invalid delay {line}"))?;
                sleep(Duration::from_millis(value));
                return Ok(serde_json::json!({"ok": true}));
            }
            if let Some(event) = line.strip_prefix("until ") {
                let event = event.trim();
                let marker = format!("[studio-ready] {event}");
                let failure = format!("[studio-failed] {event} ");
                let count = seen_ready.entry(event.to_string()).or_default();
                let deadline = Instant::now() + Duration::from_secs(60);
                loop {
                    require_running(child, line)?;
                    let data = fs::read_to_string(&log).map_err(|e| e.to_string())?;
                    if let Some(next) = data
                        .lines()
                        .filter(|s| s.ends_with(&marker) || s.starts_with(&failure))
                        .nth(*count)
                    {
                        *count += 1;
                        let failed = next.starts_with(&failure);
                        let new_events = collect_new_events(&log, &mut event_offset);
                        return Ok(serde_json::json!({
                            "ok": !failed,
                            "line": next,
                            "events": new_events,
                        }));
                    }
                    if Instant::now() > deadline {
                        return Err(format!("Timed out waiting for [studio-ready] {event}"));
                    }
                    sleep(Duration::from_millis(100));
                }
            }
            if let Some(name) = line.strip_prefix('@') {
                if name.is_empty()
                    || !name
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
                {
                    return Err(format!("Invalid capture name {name}"));
                }
                let file = out.join(format!("{name}.png"));
                let args = vec![
                    "grab".to_string(),
                    format!("out={}", file.display()),
                    "scale=1".to_string(),
                ];
                send_args(client, &args)?;
                if !valid_frame(&file) {
                    return Err(format!("Invalid frame {}", file.display()));
                }
                let ui_rows = controls(child)?;
                let ui_path = file.with_extension("ui.json");
                fs::write(&ui_path, serde_json::to_vec_pretty(&ui_rows).map_err(|e| e.to_string())?)
                    .map_err(|e| e.to_string())?;
                let scene_src = Path::new(&root).join("scene_state.json");
                let scene_path = file.with_extension("scene.json");
                if scene_src.is_file() {
                    fs::copy(&scene_src, &scene_path).map_err(|e| e.to_string())?;
                }
                let new_events = collect_new_events(&log, &mut event_offset);
                return Ok(serde_json::json!({
                    "ok": true,
                    "png": file.display().to_string(),
                    "ui": ui_path.display().to_string(),
                    "scene": scene_path.display().to_string(),
                    "events": new_events,
                }));
            }
            if let Some(id) = line.strip_prefix("!!") {
                let (x, y) = find_widget_center(child, id, false, 6)?;
                perform_click(client, x, y, true)?;
                sleep(Duration::from_millis(60));
                let new_events = collect_new_events(&log, &mut event_offset);
                return Ok(serde_json::json!({"ok": true, "x": x, "y": y, "events": new_events}));
            }
            if let Some(id) = line.strip_prefix('!') {
                let (x, y) = find_widget_center(child, id, false, 6)?;
                perform_click(client, x, y, false)?;
                sleep(Duration::from_millis(60));
                let new_events = collect_new_events(&log, &mut event_offset);
                return Ok(serde_json::json!({"ok": true, "x": x, "y": y, "events": new_events}));
            }
            if let Some(pid) = line.strip_prefix("3d-dblclick ") {
                let (x, y, ghosted) = find_3d_part_center(child, pid.trim())?;
                perform_click(client, x, y, true)?;
                sleep(Duration::from_millis(80));
                let new_events = collect_new_events(&log, &mut event_offset);
                return Ok(serde_json::json!({"ok": true, "part_id": pid.trim(), "x": x, "y": y, "ghosted": ghosted, "events": new_events}));
            }
            if let Some(pid) = line.strip_prefix("3d-click ") {
                let (x, y, ghosted) = find_3d_part_center(child, pid.trim())?;
                perform_click(client, x, y, false)?;
                sleep(Duration::from_millis(80));
                let new_events = collect_new_events(&log, &mut event_offset);
                return Ok(serde_json::json!({"ok": true, "part_id": pid.trim(), "x": x, "y": y, "ghosted": ghosted, "events": new_events}));
            }
            if let Some(rest) = line.strip_prefix("dblclick ") {
                let coords: Vec<f64> = rest
                    .split_whitespace()
                    .filter_map(|s| s.parse::<f64>().ok())
                    .collect();
                if coords.len() != 2 {
                    return Err(format!("Expected dblclick <x> <y>, got {line}"));
                }
                perform_click(client, coords[0], coords[1], true)?;
                sleep(Duration::from_millis(80));
                let new_events = collect_new_events(&log, &mut event_offset);
                return Ok(serde_json::json!({"ok": true, "x": coords[0], "y": coords[1], "events": new_events}));
            }
            if let Some(text) = line.strip_prefix("type ") {
                let args = vec![
                    "text".to_string(),
                    format!("t={}", text.replace("%APP%", workspace)),
                    "wait=1".to_string(),
                ];
                send_args(client, &args)?;
                sleep(Duration::from_millis(40));
                let new_events = collect_new_events(&log, &mut event_offset);
                return Ok(serde_json::json!({"ok": true, "events": new_events}));
            }
            let words: Vec<String> = line
                .split_whitespace()
                .map(|s| s.replace("%APP%", workspace))
                .collect();
            if words.len() == 2 && words.iter().all(|v| v.parse::<f64>().is_ok()) {
                perform_click(client, words[0].parse().unwrap(), words[1].parse().unwrap(), false)?;
                sleep(Duration::from_millis(60));
                let new_events = collect_new_events(&log, &mut event_offset);
                return Ok(serde_json::json!({"ok": true, "events": new_events}));
            }
            send_args(client, &words)?;
            sleep(Duration::from_millis(50));
            let new_events = collect_new_events(&log, &mut event_offset);
            Ok(serde_json::json!({"ok": true, "events": new_events}))
        })();
        match outcome {
            Ok(val) => println!("[reply] {val}"),
            Err(err) => {
                let new_events = collect_new_events(&log, &mut event_offset);
                let val = serde_json::json!({"ok": false, "error": err, "events": new_events});
                println!("[reply] {val}");
            }
        }
        let _ = std::io::stdout().flush();
    }
    Ok(())
}

fn click_visible(
    child: &mut Child,
    id: &str,
    expect_disabled: bool,
) -> Result<Vec<String>, String> {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let tree = controls(child)?;
        let mut matches = tree.as_array().unwrap().iter().filter(|w| w["id"] == id);
        if let Some(row) = matches.next() {
            if matches.next().is_some() {
                return Err(format!("Ambiguous control {id}"));
            }
            if row["disabled"] != expect_disabled {
                return Err(format!(
                    "Control {id} should have disabled={expect_disabled}"
                ));
            }
            let [x, y, w, h]: [f64; 4] =
                serde_json::from_value(row["bounds"].clone()).map_err(|e| e.to_string())?;
            if !(x >= 0. && y >= 0. && w > 1. && h > 1.) {
                return Err(format!("Empty control {id}"));
            }
            return Ok(vec![
                "click".into(),
                format!("x={}", x + w / 2.),
                format!("y={}", y + h / 2.),
                "wait=1".into(),
            ]);
        }
        if Instant::now() > deadline {
            return Err(format!("No visible control {id}"));
        }
        sleep(Duration::from_millis(95));
    }
}

fn drive(
    child: &mut Child,
    client: &Client,
    script: &str,
    out: &Path,
    workspace: &str,
) -> Result<(), String> {
    let mut count = 0;
    let mut seen = std::collections::HashMap::<&str, usize>::new();
    let log = Path::new(&env::var("SOLID_CAPTURE_ROOT").map_err(|e| e.to_string())?)
        .join("logs/studio.log");
    for (index, action) in script.lines().enumerate() {
        let line = action.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line == "restore engine" && script.starts_with("withhold engine\n") {
            // Only restore the link in the new session. The actual worker
            // wrapper and every other Studio process stay untouched.
            let root = env::var("SOLID_CAPTURE_ROOT").map_err(|e| e.to_string())?;
            let bin = Path::new(&root).join("bin");
            fs::hard_link(bin.join("solid-mcp"), bin.join("test-restored-mcp"))
                .map_err(|e| e.to_string())?;
            println!("{}  {line}  ok", index + 1);
            continue;
        }
        if line == "withhold engine" && index == 0 {
            continue;
        }
        if let Some(millis) = line.strip_prefix('~') {
            let value = millis
                .trim()
                .parse::<u64>()
                .map_err(|_| format!("Invalid delay {line}"))?;
            sleep(Duration::from_millis(value));
            continue;
        }
        // A painted frame and a validated model are separate milestones.
        // Only count acknowledgements emitted after UI-side validation,
        // once per receipt, in this private process's fresh log.
        if let Some(event) = line.strip_prefix("until ") {
            let (event, expect_failure) = match event.trim().strip_prefix("failure ") {
                Some(event) => (event, true),
                None => (event.trim(), false),
            };
            let expected = event;
            let event = event.strip_prefix("rejected ").unwrap_or(event);
            let marker = format!("[studio-ready] {event}");
            let rejected = format!("[studio-ready] rejected {event}");
            let failure = format!("[studio-failed] {event} ");
            let count = seen.entry(event).or_default();
            let deadline = Instant::now() + Duration::from_secs(120);
            loop {
                require_running(child, line)?;
                let log = fs::read_to_string(&log).map_err(|e| e.to_string())?;
                if let Some(error) = log.lines().find(|s| jit_failure(s)) {
                    return Err(format!(
                        "Worker startup failed while waiting for {event}: {error}"
                    ));
                }
                // Consume successes and failures in the order observed. A
                // deliberate offline rejection cannot satisfy a later retry.
                if let Some(next) = log
                    .lines()
                    .filter(|s| {
                        s.ends_with(&marker) || s.ends_with(&rejected) || s.starts_with(&failure)
                    })
                    .nth(*count)
                {
                    if next.starts_with(&failure) != expect_failure
                        || next.ends_with(&rejected) != (expected != event)
                    {
                        return Err(format!("Unexpected result for {line}: {next}"));
                    }
                    *count += 1;
                    break;
                }
                if Instant::now() > deadline {
                    return Err(format!("Missing Studio acknowledgement for {event}"));
                }
                sleep(Duration::from_millis(130));
            }
            println!("{}  {line}  ok", index + 1);
            continue;
        }
        if let Some(pattern) = line.strip_prefix("await ") {
            let parts = pattern.split('/').collect::<Vec<_>>();
            let deadline = Instant::now() + Duration::from_secs(240);
            while !present(Path::new(workspace), &parts) {
                require_running(child, line)?;
                if pattern.contains("/files/") || pattern.starts_with("out/deliverables/") {
                    let status = fs::read_to_string(&log).map_err(|e| e.to_string())?;
                    if let Some(failure) = status
                        .lines()
                        .find(|s| s.starts_with("[studio-failed] issued "))
                    {
                        return Err(failure.to_owned());
                    }
                }
                if Instant::now() > deadline {
                    return Err(format!("Timed out waiting for {pattern}"));
                }
                sleep(Duration::from_millis(175));
            }
            println!("{}  {line}  ok", index + 1);
            continue;
        }
        let mut target = None;
        let args = if let Some(name) = line.strip_prefix('@') {
            if name.is_empty()
                || !name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            {
                return Err(format!("Invalid capture name {name}"));
            }
            let file = out.join(format!("{name}.png"));
            if file.symlink_metadata().is_ok() {
                return Err(format!("Capture already exists at {}", file.display()));
            }
            let argv = vec![
                "grab".to_string(),
                format!("out={}", file.display()),
                "scale=1".to_string(),
            ];
            target = Some(file);
            argv
        } else if let Some(id) = line.strip_prefix('!') {
            click_visible(child, id, false)?
        } else if let Some(id) = line.strip_prefix("disabled ") {
            // Require a visibly disabled control, then click its physical
            // center anyway. The subsequent capture verifies that it was inert.
            click_visible(child, id, true)?
        } else if let Some(text) = line.strip_prefix("type ") {
            vec![
                "text".to_string(),
                format!("t={}", text.replace("%APP%", workspace)),
                "wait=1".to_string(),
            ]
        } else {
            let words: Vec<&str> = line.split_whitespace().collect();
            if words.len() == 2 && words.iter().all(|v| v.parse::<u32>().is_ok()) {
                vec![
                    "click".to_owned(),
                    format!("x={}", words[0]),
                    format!("y={}", words[1]),
                    "wait=1".to_owned(),
                ]
            } else if matches!(
                words[0],
                "mouse"
                    | "click"
                    | "key"
                    | "drop"
                    | "text"
                    | "window"
                    | "settled"
                    | "ping"
                    | "quit"
            ) {
                words
                    .iter()
                    .map(|s| s.replace("%APP%", workspace))
                    .collect()
            } else {
                return Err(format!("Invalid action on line {} ({line})", index + 1));
            }
        };
        print!("{}  {line}  ", index + 1);
        let mut received = false;
        let failed = app::run(client, &args, &mut |s| {
            println!("{s}");
            received = true;
            true
        })
        .map_err(|e| format!("{line} failed ({e:?})"))?;
        if failed || !received {
            return Err(format!("Studio did not acknowledge {line}"));
        }
        if let Some(file) = target {
            if !valid_frame(&file) {
                return Err(format!("Invalid frame {}", file.display()));
            }
            let tree = file.with_extension("ui.json");
            let data = serde_json::to_vec_pretty(&controls(child)?).map_err(|e| e.to_string())?;
            fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(tree)
                .and_then(|mut f| std::io::Write::write_all(&mut f, &data))
                .map_err(|e| e.to_string())?;
            count += 1;
        }
    }
    if count == 0 {
        return Err("No screenshot requested. Include @name on its own line.".to_owned());
    }
    Ok(())
}

// A lazy JIT can paint a window even after reporting a bad import in
// another workbench. A successful screenshot cannot clear that diagnostic.
fn jit_failure(line: &str) -> bool {
    line.starts_with("error: could not compile")
        || (line.starts_with("relax: ")
            && (line.contains("build script failed")
                || line.contains("name resolution error")
                || line.contains("crate substitution:")))
}

// Makepad may have completed its event loop before the private Relax
// launcher has finished flushing caches and reaping its own workers. Only
// extend the launcher deadline if the event loop actually returned. Even
// then, an absent or non-zero child exit is a failed capture.
fn wait_for_exit(
    child: &mut Child,
    log: &Path,
    app_timeout: Duration,
    cleanup_timeout: Duration,
) -> Result<(), String> {
    let started = Instant::now();
    let mut until = started + app_timeout;
    let mut cleaning = false;
    loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            return if status.success() {
                if cleaning {
                    println!(
                        "JIT launcher exited cleanly after {:.2} s",
                        started.elapsed().as_secs_f64()
                    );
                }
                Ok(())
            } else {
                Err(format!("Studio exited with {status}"))
            };
        }
        if Instant::now() >= until {
            if !cleaning
                && fs::read_to_string(log).is_ok_and(|data| {
                    data.lines().any(|line| {
                        line.contains("platform/src/os/hal/event_loop.rs:")
                            && line.trim_end().ends_with("hal: the app quit")
                    })
                })
            {
                cleaning = true;
                until = Instant::now() + cleanup_timeout;
                println!("Studio event loop finished, waiting for the JIT launcher exit status");
                continue;
            }
            // This is the private child handle. Do not target unrelated JIT sessions.
            let _ = child.kill();
            let _ = child.wait();
            return Err(if cleaning {
                "JIT launcher did not exit after the Studio event loop finished"
            } else {
                "Studio did not exit after quit"
            }
            .into());
        }
        sleep(Duration::from_millis(50));
    }
}

fn run() -> Result<(), String> {
    let root = env::var("SOLID_CAPTURE_ROOT").unwrap();
    let out = env::var("SOLID_CAPTURE_DIR").unwrap();
    let workspace = env::var("SOLIDWORKS_HOME").unwrap();
    let log = Path::new(&root).join("logs/studio.log");
    let interactive = env::var_os("SOLID_CAPTURE_ACTIONS")
        .is_some_and(|v| v == "-");
    let script = if interactive {
        String::new()
    } else {
        match env::var_os("SOLID_CAPTURE_ACTIONS") {
            Some(path) => fs::read_to_string(path).map_err(|e| e.to_string())?,
            None => "~5000\n@startup\n".to_string(),
        }
    };
    let file = fs::File::create(&log).map_err(|e| e.to_string())?;
    let mut command = Command::new(Path::new(&root).join("bin/solid-studio"));
    if script.starts_with("withhold engine\n") {
        let withheld = Path::new(&root).join("bin/test-restored-mcp");
        if withheld.symlink_metadata().is_ok() {
            return Err("Recovery exercise needs a fresh temporary directory".into());
        }
        command.env("SOLID_MCP_CLI", withheld);
    }
    let mut child = command
        .current_dir(&workspace)
        .arg("--remote")
        .args(env::args_os().skip(1))
        .stdin(Stdio::null())
        .stdout(Stdio::from(file.try_clone().map_err(|e| e.to_string())?))
        .stderr(Stdio::from(file))
        .spawn()
        .map_err(|e| e.to_string())?;
    let expected = script.trim_end().strip_suffix("\nexpect-exit");
    let result = connect(&mut child).and_then(|client| {
        let result = if interactive {
            drive_interactive(&mut child, &client, Path::new(&out), &workspace)
        } else {
            drive(
                &mut child,
                &client,
                expected.unwrap_or(&script),
                Path::new(&out),
                &workspace,
            )
        };
        if expected.is_some() && result.is_ok() {
            client.close();
            return Ok(());
        }
        // Capture always runs in a fresh, private workspace. Leave saved
        // documents intact and discard only transient state of our own child.
        let _ = app::run_line(&client, "quit", &mut |_| true);
        sleep(Duration::from_millis(420));
        if child.try_wait().ok().flatten().is_none() {
            let _ = app::run_line(&client, "key c=KeyD logo=1 wait=0", &mut |_| true);
        }
        client.close();
        result
    });
    let quit = Duration::from_secs(if expected.is_some() { 30 } else { 15 });
    let exit = wait_for_exit(&mut child, &log, quit, Duration::from_secs(90));
    let result = result.and(exit);
    if expected.is_some() && result.is_ok() {
        println!("Studio exited cleanly");
    }
    let result = result.and_then(|()| {
        let data = fs::read_to_string(&log).map_err(|e| e.to_string())?;
        match data.lines().find(|s| jit_failure(s)) {
            Some(error) => Err(format!("Studio JIT diagnostic: {error}")),
            None => Ok(()),
        }
    });
    if result.is_err() {
        if let Ok(data) = fs::read_to_string(log) {
            let lines: Vec<_> = data.lines().collect();
            for line in &lines[lines.len().saturating_sub(10)..] {
                eprintln!("{line}");
            }
        }
    }
    result
}

fn main() {
    if let Err(msg) = run() {
        eprintln!("Capture failed. {msg}");
        std::process::exit(1);
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    const QUIT: &str = "[I] platform/src/os/hal/event_loop.rs:575:17 - hal: the app quit\n";

    fn finish(marker: &str, command: &str, limit_ms: u64) -> Result<(), String> {
        let mut child = Command::new("/bin/sh")
            .args(["-c", command])
            .spawn()
            .unwrap();
        let log = env::temp_dir().join(format!(
            "solid-quit-{}-{}.log",
            std::process::id(),
            child.id()
        ));
        fs::write(&log, marker).unwrap();
        let status = wait_for_exit(
            &mut child,
            &log,
            Duration::ZERO,
            Duration::from_millis(limit_ms),
        );
        fs::remove_file(&log).unwrap();
        assert!(child.try_wait().unwrap().is_some());
        status
    }

    #[test]
    fn launcher_can_finish_after_ui_shutdown() {
        finish(QUIT, "exec /bin/sleep 0.3", 5000).unwrap();
    }

    #[test]
    fn late_error_is_not_silenced() {
        let error = finish(QUIT, "/bin/sleep 0.3 && exit 7", 5000).unwrap_err();
        assert!(error.contains("Studio exited") && error.contains('7'));
    }

    #[test]
    fn launcher_deadline_is_bounded() {
        let error = finish(QUIT, "exec /bin/sleep 5", 200).unwrap_err();
        assert!(error.contains("launcher did not exit"));
    }

    #[test]
    fn no_grace_for_absent_or_unrelated_log() {
        for marker in ["", "other.rs:20 - hal: the app quit"] {
            let error = finish(marker, "exec /bin/sleep 5", 200).unwrap_err();
            assert!(error.contains("Studio did not exit"));
        }
    }
}
