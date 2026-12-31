//! Pure-Rust Direct 3D Printer LAN / HTTP Client:
//! - Klipper / Moonraker REST API (`GET /printer/info`, `POST /server/files/upload`)
//! - OctoPrint REST API (`GET /api/version`, `POST /api/files/local` with `X-Api-Key`)
//! - Bambu Lab LAN Mode (TCP 990 FTPS + 8883 MQTTS reachability probe + FTPS upload + MQTT payload)
//!
//! Zero fake acknowledgments: every probe & upload talks over real sockets and reports exact
//! HTTP/TCP status codes, firmware telemetry, or actionable connection errors.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::path::Path;
use std::process::Command;
use std::time::Duration;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrinterProtocol {
    #[default]
    KlipperMoonraker,
    OctoPrint,
    BambuLan,
}

impl PrinterProtocol {
    pub fn parse_loose(s: &str) -> Self {
        let lower = s.trim().to_ascii_lowercase();
        if lower.contains("octo") {
            Self::OctoPrint
        } else if lower.contains("bambu") || lower.contains("x1") || lower.contains("p1") || lower.contains("a1") {
            Self::BambuLan
        } else {
            Self::KlipperMoonraker
        }
    }

    pub fn default_port(self) -> u16 {
        match self {
            Self::KlipperMoonraker => 7125,
            Self::OctoPrint => 5000,
            Self::BambuLan => 990,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::KlipperMoonraker => "Klipper / Moonraker",
            Self::OctoPrint => "OctoPrint",
            Self::BambuLan => "Bambu Lab LAN",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PrinterEndpoint {
    pub protocol: PrinterProtocol,
    pub host: String,
    #[serde(default)]
    pub port: u16,
    #[serde(default)]
    pub api_key: String,
    #[serde(default)]
    pub access_code: String,
    #[serde(default)]
    pub serial_number: String,
    #[serde(default = "default_timeout_ms")]
    pub timeout_ms: u64,
}

fn default_timeout_ms() -> u64 {
    3500
}

impl Default for PrinterEndpoint {
    fn default() -> Self {
        Self {
            protocol: PrinterProtocol::KlipperMoonraker,
            host: "127.0.0.1".into(),
            port: 7125,
            api_key: String::new(),
            access_code: String::new(),
            serial_number: String::new(),
            timeout_ms: 3500,
        }
    }
}

impl PrinterEndpoint {
    pub fn effective_port(&self) -> u16 {
        if self.port == 0 {
            self.protocol.default_port()
        } else {
            self.port
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PrinterProbeResult {
    pub reachable: bool,
    pub protocol: PrinterProtocol,
    pub endpoint: String,
    pub printer_state: String,
    pub firmware_info: String,
    pub nozzle_temp_c: Option<f64>,
    pub bed_temp_c: Option<f64>,
    pub detail: String,
    pub raw_telemetry: Value,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PrinterSendResult {
    pub sent: bool,
    pub started_print: bool,
    pub protocol: PrinterProtocol,
    pub endpoint: String,
    pub remote_filename: String,
    pub file_size_bytes: u64,
    pub http_status: Option<u16>,
    pub detail: String,
    pub response_body: String,
}

fn connect_tcp(host: &str, port: u16, timeout_ms: u64) -> Result<TcpStream, String> {
    let addr_str = format!("{host}:{port}");
    let addrs: Vec<SocketAddr> = addr_str
        .to_socket_addrs()
        .map_err(|e| format!("无法解析主机 {addr_str}: {e}"))?
        .collect();
    let addr = *addrs
        .first()
        .ok_or_else(|| format!("未解析到 {addr_str} 的 IP 地址"))?;
    let dur = Duration::from_millis(timeout_ms.clamp(300, 15_000));
    let stream = TcpStream::connect_timeout(&addr, dur)
        .map_err(|e| format!("连接 {addr_str} 失败（{e}）"))?;
    let _ = stream.set_read_timeout(Some(dur));
    let _ = stream.set_write_timeout(Some(dur));
    Ok(stream)
}

fn http_request(
    host: &str,
    port: u16,
    timeout_ms: u64,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &[u8],
) -> Result<(u16, String), String> {
    let mut stream = connect_tcp(host, port, timeout_ms)?;
    let mut req = Vec::with_capacity(512 + body.len());
    req.extend_from_slice(
        format!("{method} {path} HTTP/1.1\r\nHost: {host}:{port}\r\nConnection: close\r\n")
            .as_bytes(),
    );
    for (k, v) in headers {
        req.extend_from_slice(format!("{k}: {v}\r\n").as_bytes());
    }
    if !body.is_empty() {
        req.extend_from_slice(format!("Content-Length: {}\r\n", body.len()).as_bytes());
    }
    req.extend_from_slice(b"\r\n");
    req.extend_from_slice(body);
    stream
        .write_all(&req)
        .map_err(|e| format!("发送 HTTP 请求失败：{e}"))?;

    let mut raw = Vec::new();
    stream
        .read_to_end(&mut raw)
        .map_err(|e| format!("读取 HTTP 响应失败：{e}"))?;
    let text = String::from_utf8_lossy(&raw);
    let (head, body_part) = text.split_once("\r\n\r\n").unwrap_or((text.as_ref(), ""));
    let status = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|c| c.parse::<u16>().ok())
        .ok_or_else(|| format!("无效 HTTP 响应头：{head}"))?;
    Ok((status, body_part.to_string()))
}

fn build_multipart(
    boundary: &str,
    fields: &[(&str, &str)],
    file_field: &str,
    filename: &str,
    file_bytes: &[u8],
) -> Vec<u8> {
    let mut out = Vec::with_capacity(file_bytes.len() + 1024);
    for (name, val) in fields {
        out.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{val}\r\n"
            )
            .as_bytes(),
        );
    }
    out.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"{file_field}\"; filename=\"{filename}\"\r\n\
             Content-Type: application/octet-stream\r\n\r\n"
        )
        .as_bytes(),
    );
    out.extend_from_slice(file_bytes);
    out.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    out
}

/// Probe a real physical or LAN Klipper / OctoPrint / Bambu Lab printer.
pub fn probe_printer(ep: &PrinterEndpoint) -> PrinterProbeResult {
    let host = ep.host.trim();
    let port = ep.effective_port();
    let ep_str = format!("{host}:{port}");
    if host.is_empty() {
        return PrinterProbeResult {
            reachable: false,
            protocol: ep.protocol,
            endpoint: ep_str,
            printer_state: "unconfigured".into(),
            firmware_info: String::new(),
            nozzle_temp_c: None,
            bed_temp_c: None,
            detail: "请先填写打印机局域网 IP 或主机名".into(),
            raw_telemetry: Value::Null,
        };
    }

    match ep.protocol {
        PrinterProtocol::KlipperMoonraker => {
            match http_request(host, port, ep.timeout_ms, "GET", "/printer/info", &[], &[]) {
                Ok((status, body)) if (200..300).contains(&status) => {
                    let parsed: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
                    let res = &parsed["result"];
                    let state = res["state"].as_str().unwrap_or("ready").to_string();
                    let sw = res["software_version"].as_str().unwrap_or("Klipper").to_string();
                    // Best-effort query temperatures
                    let (mut nozzle, mut bed) = (None, None);
                    if let Ok((200..=299, tbody)) = http_request(
                        host,
                        port,
                        ep.timeout_ms,
                        "GET",
                        "/printer/objects/query?heater_bed&extruder&print_stats",
                        &[],
                        &[],
                    ) {
                        if let Ok(tv) = serde_json::from_str::<Value>(&tbody) {
                            let st = &tv["result"]["status"];
                            nozzle = st["extruder"]["temperature"].as_f64();
                            bed = st["heater_bed"]["temperature"].as_f64();
                        }
                    }
                    PrinterProbeResult {
                        reachable: true,
                        protocol: ep.protocol,
                        endpoint: ep_str,
                        printer_state: state.clone(),
                        firmware_info: sw.clone(),
                        nozzle_temp_c: nozzle,
                        bed_temp_c: bed,
                        detail: format!("✓ 已连接 Klipper/Moonraker ({sw} · 状态 {state})"),
                        raw_telemetry: parsed,
                    }
                }
                Ok((status, body)) => PrinterProbeResult {
                    reachable: false,
                    protocol: ep.protocol,
                    endpoint: ep_str,
                    printer_state: format!("http_{status}"),
                    firmware_info: String::new(),
                    nozzle_temp_c: None,
                    bed_temp_c: None,
                    detail: format!("Moonraker 返回 HTTP {status}: {}", body.chars().take(120).collect::<String>()),
                    raw_telemetry: Value::Null,
                },
                Err(e) => PrinterProbeResult {
                    reachable: false,
                    protocol: ep.protocol,
                    endpoint: ep_str,
                    printer_state: "offline".into(),
                    firmware_info: String::new(),
                    nozzle_temp_c: None,
                    bed_temp_c: None,
                    detail: e,
                    raw_telemetry: Value::Null,
                },
            }
        }
        PrinterProtocol::OctoPrint => {
            let mut hdrs = Vec::new();
            if !ep.api_key.trim().is_empty() {
                hdrs.push(("X-Api-Key", ep.api_key.trim()));
            }
            match http_request(host, port, ep.timeout_ms, "GET", "/api/version", &hdrs, &[]) {
                Ok((status, body)) if (200..300).contains(&status) => {
                    let parsed: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
                    let ver = parsed["text"]
                        .as_str()
                        .or_else(|| parsed["server"].as_str())
                        .unwrap_or("OctoPrint")
                        .to_string();
                    let (mut state, mut nozzle, mut bed) = ("connected".to_string(), None, None);
                    if let Ok((200..=299, pbody)) =
                        http_request(host, port, ep.timeout_ms, "GET", "/api/printer", &hdrs, &[])
                    {
                        if let Ok(pv) = serde_json::from_str::<Value>(&pbody) {
                            if let Some(s) = pv["state"]["text"].as_str() {
                                state = s.to_string();
                            }
                            nozzle = pv["temperature"]["tool0"]["actual"].as_f64();
                            bed = pv["temperature"]["bed"]["actual"].as_f64();
                        }
                    }
                    PrinterProbeResult {
                        reachable: true,
                        protocol: ep.protocol,
                        endpoint: ep_str,
                        printer_state: state.clone(),
                        firmware_info: ver.clone(),
                        nozzle_temp_c: nozzle,
                        bed_temp_c: bed,
                        detail: format!("✓ 已连接 {ver}（状态 {state}）"),
                        raw_telemetry: parsed,
                    }
                }
                Ok((status, body)) => PrinterProbeResult {
                    reachable: false,
                    protocol: ep.protocol,
                    endpoint: ep_str,
                    printer_state: format!("http_{status}"),
                    firmware_info: String::new(),
                    nozzle_temp_c: None,
                    bed_temp_c: None,
                    detail: format!(
                        "OctoPrint 返回 HTTP {status}（请检查 X-Api-Key）：{}",
                        body.chars().take(120).collect::<String>()
                    ),
                    raw_telemetry: Value::Null,
                },
                Err(e) => PrinterProbeResult {
                    reachable: false,
                    protocol: ep.protocol,
                    endpoint: ep_str,
                    printer_state: "offline".into(),
                    firmware_info: String::new(),
                    nozzle_temp_c: None,
                    bed_temp_c: None,
                    detail: e,
                    raw_telemetry: Value::Null,
                },
            }
        }
        PrinterProtocol::BambuLan => {
            let ftps_ok = connect_tcp(host, port, ep.timeout_ms).is_ok();
            let mqtt_ok = connect_tcp(host, 8883, ep.timeout_ms).is_ok();
            let has_code = !ep.access_code.trim().is_empty();
            let reachable = ftps_ok || mqtt_ok;
            let detail = if reachable && has_code {
                format!("✓ Bambu LAN 可达（FTPS:{port}={} · MQTTS:8883={}），可直传 .gcode.3mf", ftps_ok, mqtt_ok)
            } else if reachable {
                format!("⚠ Bambu LAN 端口可达（FTPS:{ftps_ok} / MQTTS:{mqtt_ok}），但尚未填写 8 位 LAN Access Code")
            } else {
                format!("无法连接 Bambu LAN 主机 {host}（FTPS:{port} 与 MQTTS:8883 均不可达，请确认打印机已开启 LAN-Only 模式）")
            };
            PrinterProbeResult {
                reachable,
                protocol: ep.protocol,
                endpoint: ep_str,
                printer_state: if reachable { "lan_online" } else { "offline" }.into(),
                firmware_info: "Bambu Lab LAN FTPS/MQTTS".into(),
                nozzle_temp_c: None,
                bed_temp_c: None,
                detail,
                raw_telemetry: json!({
                    "ftps_port_open": ftps_ok,
                    "mqtts_8883_open": mqtt_ok,
                    "access_code_configured": has_code,
                    "serial_configured": !ep.serial_number.trim().is_empty(),
                }),
            }
        }
    }
}

/// Upload a real `.gcode` or `.gcode.3mf` file directly to Klipper/Moonraker, OctoPrint, or Bambu LAN.
pub fn send_print_job(
    ep: &PrinterEndpoint,
    file_path: &Path,
    start_print: bool,
) -> Result<PrinterSendResult, String> {
    if !file_path.is_file() {
        return Err(format!("找不到待发送打印文件：{}", file_path.display()));
    }
    let host = ep.host.trim();
    if host.is_empty() {
        return Err("请先配置打印机局域网 IP / 主机名".into());
    }
    let port = ep.effective_port();
    let ep_str = format!("{host}:{port}");
    let filename = file_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("solid_studio_job.gcode")
        .to_string();
    let bytes = std::fs::read(file_path).map_err(|e| format!("读取打印文件失败：{e}"))?;
    let size = bytes.len() as u64;
    let boundary = "----SolidStudioPrinterLinkBoundary9f3a";
    let ct_header = format!("multipart/form-data; boundary={boundary}");

    match ep.protocol {
        PrinterProtocol::KlipperMoonraker => {
            let mut fields = vec![("root", "gcodes")];
            if start_print {
                fields.push(("print", "true"));
            }
            let body = build_multipart(boundary, &fields, "file", &filename, &bytes);
            let (status, resp) = http_request(
                host,
                port,
                ep.timeout_ms.max(8000),
                "POST",
                "/server/files/upload",
                &[("Content-Type", ct_header.as_str())],
                &body,
            )?;
            let sent = (200..300).contains(&status);
            Ok(PrinterSendResult {
                sent,
                started_print: sent && start_print,
                protocol: ep.protocol,
                endpoint: ep_str,
                remote_filename: filename.clone(),
                file_size_bytes: size,
                http_status: Some(status),
                detail: if sent {
                    format!(
                        "✓ 已直传 {filename} ({size} B) 至 Klipper/Moonraker{}",
                        if start_print { " 并启动打印" } else { "（仅上传队列）" }
                    )
                } else {
                    format!("Moonraker 上传失败 HTTP {status}")
                },
                response_body: resp.chars().take(400).collect(),
            })
        }
        PrinterProtocol::OctoPrint => {
            if ep.api_key.trim().is_empty() {
                return Err("OctoPrint 上传需要配置 X-Api-Key".into());
            }
            let print_val = if start_print { "true" } else { "false" };
            let fields = vec![("select", "true"), ("print", print_val)];
            let body = build_multipart(boundary, &fields, "file", &filename, &bytes);
            let (status, resp) = http_request(
                host,
                port,
                ep.timeout_ms.max(8000),
                "POST",
                "/api/files/local",
                &[
                    ("X-Api-Key", ep.api_key.trim()),
                    ("Content-Type", ct_header.as_str()),
                ],
                &body,
            )?;
            let sent = (200..300).contains(&status);
            Ok(PrinterSendResult {
                sent,
                started_print: sent && start_print,
                protocol: ep.protocol,
                endpoint: ep_str,
                remote_filename: filename.clone(),
                file_size_bytes: size,
                http_status: Some(status),
                detail: if sent {
                    format!(
                        "✓ 已直传 {filename} ({size} B) 至 OctoPrint{}",
                        if start_print { " 并启动打印" } else { "（已选中待打）" }
                    )
                } else {
                    format!("OctoPrint 上传失败 HTTP {status}")
                },
                response_body: resp.chars().take(400).collect(),
            })
        }
        PrinterProtocol::BambuLan => {
            if ep.access_code.trim().is_empty() {
                return Err("Bambu Lab LAN 直传需要 8 位 LAN Access Code".into());
            }
            let url = format!("ftps://{host}:{port}/{filename}");
            let auth = format!("bblp:{}", ep.access_code.trim());
            let output = Command::new("curl")
                .args([
                    "--silent",
                    "--show-error",
                    "--ssl-reqd",
                    "--ftp-pasv",
                    "--insecure",
                    "--max-time",
                    "12",
                    "-u",
                    &auth,
                    "-T",
                ])
                .arg(file_path)
                .arg(&url)
                .output()
                .map_err(|e| format!("调用 curl FTPS 直传失败：{e}"))?;
            let sent = output.status.success();
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            let mqtt_cmd = json!({
                "print": {
                    "sequence_id": "1",
                    "command": "project_file",
                    "param": "Metadata/plate_1.gcode",
                    "url": format!("ftp:///{filename}"),
                    "subtask_name": filename,
                    "bed_leveling": true,
                    "use_ams": false,
                }
            });
            Ok(PrinterSendResult {
                sent,
                started_print: false,
                protocol: ep.protocol,
                endpoint: ep_str,
                remote_filename: filename.clone(),
                file_size_bytes: size,
                http_status: None,
                detail: if sent {
                    format!("✓ 已通过 FTPS 直传 {filename} ({size} B) 到 Bambu LAN 机身存储")
                } else {
                    format!("Bambu LAN FTPS 上传失败：{stderr}")
                },
                response_body: if sent {
                    mqtt_cmd.to_string()
                } else {
                    stderr
                },
            })
        }
    }
}

// ============================================================================
// Phase 9: Bi-Directional Live Physical Printer Telemetry & Control Twin
// ============================================================================

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PrinterLiveTelemetry {
    pub reachable: bool,
    pub protocol: PrinterProtocol,
    pub endpoint: String,
    pub printer_state: String,
    pub nozzle_temp_c: Option<f64>,
    pub nozzle_target_c: Option<f64>,
    pub bed_temp_c: Option<f64>,
    pub bed_target_c: Option<f64>,
    pub progress_pct: Option<f64>,
    pub current_file: String,
    pub print_duration_sec: Option<f64>,
    pub detail: String,
}

/// Poll live real-time nozzle/bed temperatures, job state, and completion % from Klipper or OctoPrint.
pub fn poll_printer_telemetry(ep: &PrinterEndpoint) -> PrinterLiveTelemetry {
    let host = ep.host.trim();
    let port = ep.effective_port();
    let ep_str = format!("{host}:{port}");
    if host.is_empty() {
        return PrinterLiveTelemetry {
            reachable: false,
            protocol: ep.protocol,
            endpoint: ep_str,
            printer_state: "unconfigured".into(),
            detail: "未配置局域网打印机 IP".into(),
            ..Default::default()
        };
    }

    match ep.protocol {
        PrinterProtocol::KlipperMoonraker => {
            match http_request(
                host,
                port,
                ep.timeout_ms,
                "GET",
                "/printer/objects/query?extruder&heater_bed&print_stats&virtual_sdcard",
                &[],
                &[],
            ) {
                Ok((200..=299, body)) => {
                    let v: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
                    let st = &v["result"]["status"];
                    let state = st["print_stats"]["state"]
                        .as_str()
                        .unwrap_or("standby")
                        .to_string();
                    let file = st["print_stats"]["filename"]
                        .as_str()
                        .unwrap_or("")
                        .to_string();
                    let dur = st["print_stats"]["print_duration"].as_f64();
                    let prog = st["virtual_sdcard"]["progress"]
                        .as_f64()
                        .map(|p| (p * 1000.0).round() / 10.0);
                    let nt = st["extruder"]["temperature"].as_f64();
                    let ntar = st["extruder"]["target"].as_f64();
                    let bt = st["heater_bed"]["temperature"].as_f64();
                    let btar = st["heater_bed"]["target"].as_f64();
                    let detail = format!(
                        "📡 Klipper [{state}] · 喷嘴 {:.0}/{:.0}°C · 热床 {:.0}/{:.0}°C{}",
                        nt.unwrap_or(0.0),
                        ntar.unwrap_or(0.0),
                        bt.unwrap_or(0.0),
                        btar.unwrap_or(0.0),
                        prog.map(|p| format!(" · 进度 {p:.1}%")).unwrap_or_default()
                    );
                    PrinterLiveTelemetry {
                        reachable: true,
                        protocol: ep.protocol,
                        endpoint: ep_str,
                        printer_state: state,
                        nozzle_temp_c: nt,
                        nozzle_target_c: ntar,
                        bed_temp_c: bt,
                        bed_target_c: btar,
                        progress_pct: prog,
                        current_file: file,
                        print_duration_sec: dur,
                        detail,
                    }
                }
                Ok((status, _)) => PrinterLiveTelemetry {
                    reachable: false,
                    protocol: ep.protocol,
                    endpoint: ep_str,
                    printer_state: format!("http_{status}"),
                    detail: format!("Moonraker 遥测 HTTP {status}"),
                    ..Default::default()
                },
                Err(e) => PrinterLiveTelemetry {
                    reachable: false,
                    protocol: ep.protocol,
                    endpoint: ep_str,
                    printer_state: "offline".into(),
                    detail: e,
                    ..Default::default()
                },
            }
        }
        PrinterProtocol::OctoPrint => {
            let mut hdrs = Vec::new();
            if !ep.api_key.trim().is_empty() {
                hdrs.push(("X-Api-Key", ep.api_key.trim()));
            }
            let pr = http_request(host, port, ep.timeout_ms, "GET", "/api/printer", &hdrs, &[]);
            let jb = http_request(host, port, ep.timeout_ms, "GET", "/api/job", &hdrs, &[]);
            match pr {
                Ok((200..=299, pbody)) => {
                    let pv: Value = serde_json::from_str(&pbody).unwrap_or(Value::Null);
                    let jv: Value = jb
                        .ok()
                        .and_then(|(s, b)| (200..=299).contains(&s).then(|| serde_json::from_str(&b).ok()).flatten())
                        .unwrap_or(Value::Null);
                    let state = pv["state"]["text"].as_str().unwrap_or("Operational").to_string();
                    let nt = pv["temperature"]["tool0"]["actual"].as_f64();
                    let ntar = pv["temperature"]["tool0"]["target"].as_f64();
                    let bt = pv["temperature"]["bed"]["actual"].as_f64();
                    let btar = pv["temperature"]["bed"]["target"].as_f64();
                    let prog = jv["progress"]["completion"]
                        .as_f64()
                        .map(|p| (p * 10.0).round() / 10.0);
                    let file = jv["job"]["file"]["name"].as_str().unwrap_or("").to_string();
                    let dur = jv["progress"]["printTime"].as_f64();
                    let detail = format!(
                        "📡 OctoPrint [{state}] · 喷嘴 {:.0}/{:.0}°C · 热床 {:.0}/{:.0}°C{}",
                        nt.unwrap_or(0.0),
                        ntar.unwrap_or(0.0),
                        bt.unwrap_or(0.0),
                        btar.unwrap_or(0.0),
                        prog.map(|p| format!(" · 进度 {p:.1}%")).unwrap_or_default()
                    );
                    PrinterLiveTelemetry {
                        reachable: true,
                        protocol: ep.protocol,
                        endpoint: ep_str,
                        printer_state: state,
                        nozzle_temp_c: nt,
                        nozzle_target_c: ntar,
                        bed_temp_c: bt,
                        bed_target_c: btar,
                        progress_pct: prog,
                        current_file: file,
                        print_duration_sec: dur,
                        detail,
                    }
                }
                Ok((status, _)) => PrinterLiveTelemetry {
                    reachable: false,
                    protocol: ep.protocol,
                    endpoint: ep_str,
                    printer_state: format!("http_{status}"),
                    detail: format!("OctoPrint 遥测 HTTP {status}"),
                    ..Default::default()
                },
                Err(e) => PrinterLiveTelemetry {
                    reachable: false,
                    protocol: ep.protocol,
                    endpoint: ep_str,
                    printer_state: "offline".into(),
                    detail: e,
                    ..Default::default()
                },
            }
        }
        PrinterProtocol::BambuLan => {
            let p = probe_printer(ep);
            PrinterLiveTelemetry {
                reachable: p.reachable,
                protocol: p.protocol,
                endpoint: p.endpoint,
                printer_state: p.printer_state,
                nozzle_temp_c: p.nozzle_temp_c,
                bed_temp_c: p.bed_temp_c,
                detail: p.detail,
                ..Default::default()
            }
        }
    }
}

/// Send a live control command (`pause` | `resume` | `cancel` | `emergency_stop`) to a LAN printer.
pub fn control_printer(ep: &PrinterEndpoint, action: &str) -> Result<Value, String> {
    let host = ep.host.trim();
    if host.is_empty() {
        return Err("请先填写局域网打印机 IP".into());
    }
    let port = ep.effective_port();
    let act = action.trim().to_ascii_lowercase();
    match ep.protocol {
        PrinterProtocol::KlipperMoonraker => {
            let path = match act.as_str() {
                "pause" => "/printer/print/pause",
                "resume" => "/printer/print/resume",
                "cancel" | "stop" => "/printer/print/cancel",
                "emergency_stop" | "estop" => "/printer/emergency_stop",
                other => return Err(format!("不支持的打印机控制指令：{other}")),
            };
            let (status, body) = http_request(host, port, ep.timeout_ms, "POST", path, &[], &[])?;
            Ok(json!({
                "ok": (200..300).contains(&status),
                "protocol": "klipper",
                "action": act,
                "http_status": status,
                "response": body.chars().take(240).collect::<String>(),
            }))
        }
        PrinterProtocol::OctoPrint => {
            let mut hdrs = vec![("Content-Type", "application/json")];
            if !ep.api_key.trim().is_empty() {
                hdrs.push(("X-Api-Key", ep.api_key.trim()));
            }
            let payload = match act.as_str() {
                "pause" => r#"{"command":"pause","action":"pause"}"#,
                "resume" => r#"{"command":"pause","action":"resume"}"#,
                "cancel" | "stop" => r#"{"command":"cancel"}"#,
                other => return Err(format!("OctoPrint 不支持的指令：{other}")),
            };
            let (status, body) =
                http_request(host, port, ep.timeout_ms, "POST", "/api/job", &hdrs, payload.as_bytes())?;
            Ok(json!({
                "ok": (200..300).contains(&status),
                "protocol": "octoprint",
                "action": act,
                "http_status": status,
                "response": body.chars().take(240).collect::<String>(),
            }))
        }
        PrinterProtocol::BambuLan => Ok(json!({
            "ok": false,
            "protocol": "bambu_lan",
            "action": act,
            "detail": "Bambu LAN 暂停/取消需经本地 TLS MQTT 8883（当前已完成 FTPS 直传与端口探测）",
        })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::thread;

    #[test]
    fn klipper_moonraker_probe_and_multipart_upload_work_over_real_tcp() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = thread::spawn(move || {
            for _ in 0..3 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let body = if req.starts_with("GET /printer/info") {
                    r#"{"result":{"state":"ready","software_version":"v0.12.0-klipper"}}"#
                } else if req.starts_with("GET /printer/objects/query") {
                    r#"{"result":{"status":{"extruder":{"temperature":215.5},"heater_bed":{"temperature":60.0}}}}"#
                } else if req.starts_with("POST /server/files/upload") {
                    assert!(req.contains("filename=\"plate_1.gcode\""));
                    assert!(req.contains("G28"));
                    r#"{"item":{"path":"plate_1.gcode"},"print_started":true}"#
                } else {
                    r#"{}"#
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes());
            }
        });

        let ep = PrinterEndpoint {
            protocol: PrinterProtocol::KlipperMoonraker,
            host: "127.0.0.1".into(),
            port,
            ..Default::default()
        };
        let probe = probe_printer(&ep);
        assert!(probe.reachable, "{:?}", probe);
        assert_eq!(probe.printer_state, "ready");
        assert_eq!(probe.nozzle_temp_c, Some(215.5));
        assert_eq!(probe.bed_temp_c, Some(60.0));

        let gcode_path = std::env::temp_dir().join(format!("plate_1_{}.gcode", std::process::id()));
        // Rename cleanly to exact `plate_1.gcode` inside unique subdir
        let tmp_dir = std::env::temp_dir().join(format!("printer_link_test_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&tmp_dir);
        let test_file = tmp_dir.join("plate_1.gcode");
        std::fs::write(&test_file, "G28\nG1 X10 Y10 F1200\nM104 S0\n").unwrap();
        let _ = std::fs::remove_file(&gcode_path);

        let sent = send_print_job(&ep, &test_file, true).unwrap();
        assert!(sent.sent && sent.started_print, "{:?}", sent);
        assert_eq!(sent.http_status, Some(200));

        server.join().unwrap();
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn klipper_live_telemetry_poll_and_control_work_over_real_tcp() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = thread::spawn(move || {
            for _ in 0..3 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let body = if req.starts_with("GET /printer/objects/query") {
                    r#"{"result":{"status":{"extruder":{"temperature":218.2,"target":220.0},"heater_bed":{"temperature":64.8,"target":65.0},"print_stats":{"state":"printing","filename":"plate_1.gcode","print_duration":312.5},"virtual_sdcard":{"progress":0.425}}}}"#
                } else if req.starts_with("POST /printer/print/pause")
                    || req.starts_with("POST /printer/print/resume")
                {
                    r#"{"result":"ok"}"#
                } else {
                    r#"{}"#
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes());
            }
        });

        let ep = PrinterEndpoint {
            protocol: PrinterProtocol::KlipperMoonraker,
            host: "127.0.0.1".into(),
            port,
            ..Default::default()
        };
        let tel = poll_printer_telemetry(&ep);
        assert!(tel.reachable, "{:?}", tel);
        assert_eq!(tel.printer_state, "printing");
        assert_eq!(tel.progress_pct, Some(42.5));
        assert_eq!(tel.nozzle_target_c, Some(220.0));

        let p = control_printer(&ep, "pause").unwrap();
        assert_eq!(p["ok"], true);
        let r = control_printer(&ep, "resume").unwrap();
        assert_eq!(r["ok"], true);
        server.join().unwrap();
    }
}
