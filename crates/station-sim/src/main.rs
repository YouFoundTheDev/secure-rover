use rover_core::{
    encode_control_packet, decode_control_packet, CommandPacket, ControlFlags, ControlPayload,
    FaultConfig, FaultMode, LinkPolicy, ManualDrive, MotorOutput, Mode, RoverController,
    RoverState, Telemetry,
};
use rustls::{
    pki_types::{CertificateDer, PrivateKeyDer},
    ServerConfig, ServerConnection, StreamOwned,
};
use station_core::{
    decode_station_report, encode_dashboard_command, AuthoritySource, DashboardCommandState,
    DashboardLinkStatus, StationReport, StationSnapshot, CONTROL_PERIOD_MS,
    DASHBOARD_COMMAND_MAX_LEN, STATION_REPORT_MAX_LEN,
};
use std::{
    collections::{HashMap, VecDeque},
    env, fs,
    io::{self, BufReader, Read, Write},
    net::{SocketAddr, TcpListener, TcpStream, UdpSocket},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const HTTP_ADDRESS: &str = "127.0.0.1:8787";
const HTTPS_ADDRESS: &str = "127.0.0.1:8443";
const DEFAULT_STATION_ADDR: &str = "192.168.4.1:5020";
const DEFAULT_LISTEN_ADDR: &str = "0.0.0.0:5021";
const MAX_EVENTS: usize = 80;
const DASH_CRITICAL_THRESHOLD_CM: u16 = 14;
const DASH_STOP_THRESHOLD_CM: u16 = 24;
const DASH_CLEAR_THRESHOLD_CM: u16 = 38;
const DEFAULT_DASHBOARD_TOKEN: &str = "rover-2026-local";
const CSP_HEADER: &str =
    "default-src 'self'; script-src 'self'; style-src 'self'; connect-src 'self'; img-src 'self' data:; base-uri 'none'; frame-ancestors 'none'";

fn main() -> io::Result<()> {
    let options = ServerOptions::parse(env::args().skip(1))?;

    if options.scenario {
        run_scenario();
        return Ok(());
    }

    let context = Arc::new(ServerContext {
        app: Arc::new(Mutex::new(AppModel::new())),
        api_token: options.dashboard_token.clone(),
        secure_transport: matches!(options.mode, ServerMode::Https { .. }),
        channel_label: if matches!(options.mode, ServerMode::Https { .. }) {
            "HTTPS/TLS"
        } else {
            "HTTP DEV"
        },
    });
    spawn_station_link(
        Arc::clone(&context.app),
        options.station_addr,
        options.listen_addr,
    );

    match options.mode {
        ServerMode::Http => run_http(Arc::clone(&context), &options.address)?,
        ServerMode::Https {
            cert_path,
            key_path,
        } => run_https(Arc::clone(&context), &options.address, &cert_path, &key_path)?,
    }

    Ok(())
}

struct ServerContext {
    app: Arc<Mutex<AppModel>>,
    api_token: String,
    secure_transport: bool,
    channel_label: &'static str,
}

fn run_http(context: Arc<ServerContext>, address: &str) -> io::Result<()> {
    let listener = TcpListener::bind(address)?;
    println!("Secure rover control station running at http://{address}");
    println!("Open dashboard: http://{address}/");
    println!("Dashboard API token: {}", context.api_token);
    println!("Scenario smoke test: cargo run -p station-sim -- --scenario");

    for stream in listener.incoming() {
        match stream {
            Ok(mut stream) => {
                let context = Arc::clone(&context);
                thread::spawn(move || {
                    if let Err(error) = handle_connection(&mut stream, context) {
                        eprintln!("request error: {error}");
                    }
                });
            }
            Err(error) => eprintln!("connection error: {error}"),
        }
    }

    Ok(())
}

fn run_https(
    context: Arc<ServerContext>,
    address: &str,
    cert_path: &Path,
    key_path: &Path,
) -> io::Result<()> {
    let tls_config = Arc::new(load_tls_config(cert_path, key_path)?);
    let listener = TcpListener::bind(address)?;

    println!("Secure rover control station running at https://{address}");
    println!("Open dashboard: https://{address}/");
    println!("Using certificate: {}", cert_path.display());
    println!("Dashboard API token: {}", context.api_token);

    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                let context = Arc::clone(&context);
                let tls_config = Arc::clone(&tls_config);
                thread::spawn(move || {
                    if let Err(error) = handle_tls_connection(stream, tls_config, context) {
                        eprintln!("tls request error: {error}");
                    }
                });
            }
            Err(error) => eprintln!("tls connection error: {error}"),
        }
    }

    Ok(())
}

fn load_tls_config(cert_path: &Path, key_path: &Path) -> io::Result<ServerConfig> {
    let cert_file = fs::File::open(cert_path)?;
    let key_file = fs::File::open(key_path)?;
    let mut cert_reader = BufReader::new(cert_file);
    let mut key_reader = BufReader::new(key_file);

    let cert_chain: Vec<CertificateDer<'static>> =
        rustls_pemfile::certs(&mut cert_reader).collect::<Result<_, _>>()?;
    let key: PrivateKeyDer<'static> = rustls_pemfile::private_key(&mut key_reader)?
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "missing TLS private key"))?;

    ServerConfig::builder()
        .with_no_client_auth()
        .with_single_cert(cert_chain, key)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))
}

fn spawn_station_link(app: Arc<Mutex<AppModel>>, station_addr: SocketAddr, listen_addr: SocketAddr) {
    thread::spawn(move || {
        let socket = match UdpSocket::bind(listen_addr) {
            Ok(socket) => socket,
            Err(error) => {
                let mut model = app.lock().expect("station model mutex poisoned");
                model.set_transport_status(false, true);
                model.push_event(&format!("udp bind failed: {error}"));
                return;
            }
        };

        let _ = socket.set_nonblocking(true);
        {
            let mut model = app.lock().expect("station model mutex poisoned");
            model.set_transport_status(true, false);
                model.push_event(&format!("station bridge {}", listen_addr));
        }

        let mut rx_buf = [0u8; STATION_REPORT_MAX_LEN];

        loop {
            let outbound = {
                let mut model = app.lock().expect("station model mutex poisoned");
                model.build_dashboard_command()
            };

            if let Some(packet) = outbound {
                if let Err(error) = socket.send_to(&packet, station_addr) {
                    let mut model = app.lock().expect("station model mutex poisoned");
                    model.set_transport_status(false, true);
                    model.push_event(&format!("station send failed: {error}"));
                }
            }

            loop {
                match socket.recv_from(&mut rx_buf) {
                    Ok((len, _)) if len <= STATION_REPORT_MAX_LEN => {
                        let mut model = app.lock().expect("station model mutex poisoned");
                        model.ingest_station_report_bytes(&rx_buf[..len]);
                    }
                    Ok(_) => {}
                    Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                    Err(error) => {
                        let mut model = app.lock().expect("station model mutex poisoned");
                        model.set_transport_status(false, true);
                        model.push_event(&format!("udp recv failed: {error}"));
                        break;
                    }
                }
            }

            thread::sleep(Duration::from_millis(u64::from(CONTROL_PERIOD_MS)));
        }
    });
}

fn handle_tls_connection(
    stream: TcpStream,
    config: Arc<ServerConfig>,
    context: Arc<ServerContext>,
) -> io::Result<()> {
    let connection = ServerConnection::new(config)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    let mut tls_stream = StreamOwned::new(connection, stream);
    handle_connection(&mut tls_stream, context)
}

fn handle_connection<S>(stream: &mut S, context: Arc<ServerContext>) -> io::Result<()>
where
    S: Read + Write,
{
    let request_bytes = read_http_request(stream)?;
    if request_bytes.is_empty() {
        return Ok(());
    }

    let request = String::from_utf8_lossy(&request_bytes);
    let parsed = match Request::parse(&request) {
        Some(request) => request,
        None => {
            write_response(
                stream,
                400,
                "Bad Request",
                "text/plain; charset=utf-8",
                b"bad request",
                context.secure_transport,
            )?;
            return Ok(());
        }
    };

    if parsed.path.starts_with("/api/") && !request_has_token(&parsed, &context.api_token) {
        return write_response(
            stream,
            401,
            "Unauthorized",
            "application/json; charset=utf-8",
            br#"{"ok":false,"error":"unauthorized"}"#,
            context.secure_transport,
        );
    }

    match (parsed.method.as_str(), parsed.path.as_str()) {
        ("GET", "/") | ("GET", "/index.html") => serve_file(
            stream,
            "dashboard/static/index.html",
            context.secure_transport,
        ),
        ("GET", "/styles.css") => {
            serve_file(stream, "dashboard/static/styles.css", context.secure_transport)
        }
        ("GET", "/app.js") => {
            serve_file(stream, "dashboard/static/app.js", context.secure_transport)
        }
        ("GET", "/config.js") => serve_dashboard_config(stream, &context),
        ("GET", "/api/telemetry") => {
            let body = context
                .app
                .lock()
                .expect("station model mutex poisoned")
                .telemetry_json(context.channel_label, context.secure_transport);
            write_response(
                stream,
                200,
                "OK",
                "application/json; charset=utf-8",
                body.as_bytes(),
                context.secure_transport,
            )
        }
        ("GET", "/api/events") => {
            let body = context
                .app
                .lock()
                .expect("station model mutex poisoned")
                .events_json();
            write_response(
                stream,
                200,
                "OK",
                "application/json; charset=utf-8",
                body.as_bytes(),
                context.secure_transport,
            )
        }
        ("POST", "/api/command") => {
            let fields = parse_form(parsed.body);
            let mut model = context.app.lock().expect("station model mutex poisoned");
            model.set_command(&fields);
            write_json_ok(stream, context.secure_transport)
        }
        ("POST", "/api/fault") => {
            let fields = parse_form(parsed.body);
            let mut model = context.app.lock().expect("station model mutex poisoned");
            model.set_fault(&fields);
            write_json_ok(stream, context.secure_transport)
        }
        ("POST", "/api/estop") => {
            let mut model = context.app.lock().expect("station model mutex poisoned");
            model.estop();
            write_json_ok(stream, context.secure_transport)
        }
        ("POST", "/api/reset") => {
            let mut model = context.app.lock().expect("station model mutex poisoned");
            model.reset();
            write_json_ok(stream, context.secure_transport)
        }
        _ => write_response(
            stream,
            404,
            "Not Found",
            "text/plain; charset=utf-8",
            b"not found",
            context.secure_transport,
        ),
    }
}

fn read_http_request<S>(stream: &mut S) -> io::Result<Vec<u8>>
where
    S: Read,
{
    let mut buffer = Vec::with_capacity(2048);
    let mut chunk = [0u8; 1024];
    let mut header_end = None;
    let mut expected_len = None;

    loop {
        let read = stream.read(&mut chunk)?;
        if read == 0 {
            break;
        }
        buffer.extend_from_slice(&chunk[..read]);

        if header_end.is_none() {
            header_end = find_header_end(&buffer);
            if let Some(end) = header_end {
                expected_len = Some(end + content_length(&buffer[..end]).unwrap_or(0));
            }
        }

        if let Some(expected_len) = expected_len {
            if buffer.len() >= expected_len {
                break;
            }
        }

        if buffer.len() >= 32 * 1024 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "request too large",
            ));
        }
    }

    Ok(buffer)
}

fn find_header_end(buffer: &[u8]) -> Option<usize> {
    buffer
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .map(|position| position + 4)
}

fn content_length(header: &[u8]) -> Option<usize> {
    let header = core::str::from_utf8(header).ok()?;
    for line in header.lines() {
        let (name, value) = line.split_once(':')?;
        if name.eq_ignore_ascii_case("content-length") {
            return value.trim().parse().ok();
        }
    }
    None
}

fn serve_file<S>(stream: &mut S, path: &str, secure_transport: bool) -> io::Result<()>
where
    S: Write,
{
    let full_path = Path::new(path);
    let mime = match full_path.extension().and_then(|ext| ext.to_str()) {
        Some("html") => "text/html; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("js") => "application/javascript; charset=utf-8",
        _ => "application/octet-stream",
    };

    match fs::read(full_path) {
        Ok(bytes) => write_response(stream, 200, "OK", mime, &bytes, secure_transport),
        Err(_) => write_response(
            stream,
            404,
            "Not Found",
            "text/plain; charset=utf-8",
            b"missing static file",
            secure_transport,
        ),
    }
}

fn serve_dashboard_config<S>(stream: &mut S, context: &ServerContext) -> io::Result<()>
where
    S: Write,
{
    let mut body = String::from("window.__SECURE_ROVER_CONFIG__ = Object.freeze({");
    body.push_str("apiBase:\"/api\",");
    body.push_str("apiToken:\"");
    push_json_string(&mut body, &context.api_token);
    body.push_str("\",");
    body.push_str("secureTransport:");
    body.push_str(if context.secure_transport { "true" } else { "false" });
    body.push_str(",channelLabel:\"");
    push_json_string(&mut body, context.channel_label);
    body.push_str("\",pollingMs:300});");

    write_response(
        stream,
        200,
        "OK",
        "application/javascript; charset=utf-8",
        body.as_bytes(),
        context.secure_transport,
    )
}

fn write_json_ok<S>(stream: &mut S, secure_transport: bool) -> io::Result<()>
where
    S: Write,
{
    write_response(
        stream,
        200,
        "OK",
        "application/json; charset=utf-8",
        br#"{"ok":true}"#,
        secure_transport,
    )
}

fn write_response<S>(
    stream: &mut S,
    status: u16,
    reason: &str,
    content_type: &str,
    body: &[u8],
    secure_transport: bool,
) -> io::Result<()>
where
    S: Write,
{
    write!(
        stream,
        "HTTP/1.1 {status} {reason}\r\n\
        Content-Type: {content_type}\r\n\
        Content-Length: {}\r\n\
        Cache-Control: no-store\r\n\
        X-Content-Type-Options: nosniff\r\n\
        X-Frame-Options: DENY\r\n\
        Referrer-Policy: no-referrer\r\n\
        Cross-Origin-Resource-Policy: same-origin\r\n\
        Content-Security-Policy: {CSP_HEADER}\r\n",
        body.len()
    )?;
    if secure_transport {
        write!(stream, "Strict-Transport-Security: max-age=86400\r\n")?;
    }
    write!(stream, "Connection: close\r\n\r\n")?;
    stream.write_all(body)
}

#[derive(Debug)]
struct ServerOptions {
    scenario: bool,
    address: String,
    mode: ServerMode,
    dashboard_token: String,
    station_addr: SocketAddr,
    listen_addr: SocketAddr,
}

#[derive(Debug)]
enum ServerMode {
    Http,
    Https {
        cert_path: PathBuf,
        key_path: PathBuf,
    },
}

impl ServerOptions {
    fn parse<I>(args: I) -> io::Result<Self>
    where
        I: IntoIterator<Item = String>,
    {
        let mut scenario = false;
        let mut https = false;
        let mut address: Option<String> = None;
        let mut cert_path = PathBuf::from("certs/dashboard.crt");
        let mut key_path = PathBuf::from("certs/dashboard.key");
        let mut station_addr: SocketAddr = DEFAULT_STATION_ADDR.parse().expect("valid station addr");
        let mut listen_addr: SocketAddr = DEFAULT_LISTEN_ADDR.parse().expect("valid listen addr");
        let mut dashboard_token = env::var("DASHBOARD_TOKEN").unwrap_or_else(|_| {
            fallback_dashboard_token()
                .unwrap_or_else(|| DEFAULT_DASHBOARD_TOKEN.to_string())
        });

        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--scenario" => scenario = true,
                "--https" => https = true,
                "--addr" => {
                    address = Some(next_arg(&mut args, "--addr")?);
                }
                "--cert" => {
                    cert_path = PathBuf::from(next_arg(&mut args, "--cert")?);
                }
                "--key" => {
                    key_path = PathBuf::from(next_arg(&mut args, "--key")?);
                }
                "--station-addr" => {
                    station_addr = next_arg(&mut args, "--station-addr")?
                        .parse()
                        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "invalid --station-addr"))?;
                }
                "--listen-addr" => {
                    listen_addr = next_arg(&mut args, "--listen-addr")?
                        .parse()
                        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "invalid --listen-addr"))?;
                }
                "--token" => {
                    dashboard_token = next_arg(&mut args, "--token")?;
                }
                "--help" | "-h" => {
                    print_help();
                    std::process::exit(0);
                }
                unknown => {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        format!("unknown argument: {unknown}"),
                    ));
                }
            }
        }

        let mode = if https {
            ServerMode::Https {
                cert_path,
                key_path,
            }
        } else {
            ServerMode::Http
        };

        Ok(Self {
            scenario,
            address: address.unwrap_or_else(|| {
                if https {
                    HTTPS_ADDRESS.to_string()
                } else {
                    HTTP_ADDRESS.to_string()
                }
            }),
            mode,
            dashboard_token,
            station_addr,
            listen_addr,
        })
    }
}

fn next_arg<I>(args: &mut I, name: &str) -> io::Result<String>
where
    I: Iterator<Item = String>,
{
    args.next().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("missing value for {name}"),
        )
    })
}

fn print_help() {
    println!(
        "station-sim options:\n  --scenario\n  --https --cert <path> --key <path>\n  --addr <host:port>\n  --token <dashboard-api-token>\n  --station-addr <ip:port>\n  --listen-addr <ip:port>"
    );
}

struct Request<'a> {
    method: String,
    path: String,
    headers: HashMap<String, String>,
    body: &'a str,
}

impl<'a> Request<'a> {
    fn parse(raw: &'a str) -> Option<Self> {
        let (head, body) = raw.split_once("\r\n\r\n").unwrap_or((raw, ""));
        let mut lines = head.lines();
        let first = lines.next()?;
        let mut parts = first.split_whitespace();
        let method = parts.next()?.to_string();
        let path = parts.next()?.split('?').next()?.to_string();
        let mut headers = HashMap::new();

        for line in lines {
            let (name, value) = line.split_once(':')?;
            headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_string());
        }

        Some(Self {
            method,
            path,
            headers,
            body,
        })
    }

    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .get(&name.to_ascii_lowercase())
            .map(String::as_str)
    }
}

fn request_has_token(request: &Request<'_>, expected_token: &str) -> bool {
    request
        .header("authorization")
        .and_then(|value| value.strip_prefix("Bearer "))
        .is_some_and(|token| token == expected_token)
}

fn fallback_dashboard_token() -> Option<String> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_nanos();
    Some(format!("rover-{nanos:x}"))
}

struct AppModel {
    command: DashboardCommandState,
    snapshot: StationSnapshot,
    authority: AuthoritySource,
    wifi_ready: bool,
    wifi_error: bool,
    wifi_stage: u8,
    started: Instant,
    events: VecDeque<String>,
}

impl AppModel {
    fn new() -> Self {
        let mut model = Self {
            command: DashboardCommandState::default(),
            snapshot: StationSnapshot::default(),
            authority: AuthoritySource::Local,
            wifi_ready: false,
            wifi_error: false,
            wifi_stage: 0,
            started: Instant::now(),
            events: VecDeque::new(),
        };
        model.push_event("station boot");
        model
    }

    fn now_ms(&self) -> u32 {
        self.started.elapsed().as_millis().min(u128::from(u32::MAX)) as u32
    }

    fn reset(&mut self) {
        self.command = DashboardCommandState {
            loss_percent: self.command.loss_percent,
            delay_ms: self.command.delay_ms,
            reset_count: self.command.reset_count.wrapping_add(1),
            ..DashboardCommandState::default()
        };
        self.push_event("reset");
    }

    fn set_transport_status(&mut self, ready: bool, error: bool) {
        self.snapshot.transport_status = if error {
            station_core::TransportStatus::Error
        } else if ready {
            station_core::TransportStatus::Ready
        } else {
            station_core::TransportStatus::Waiting
        };
    }

    fn set_command(&mut self, fields: &HashMap<String, String>) {
        let before = self.command;

        if let Some(mode) = fields.get("mode").and_then(|value| parse_mode(value)) {
            self.command.mode = mode;
        }

        if let Some(armed) = fields.get("arm").and_then(|value| parse_bool(value)) {
            self.command.armed = armed;
        }

        let throttle = fields
            .get("throttle")
            .and_then(|value| value.parse::<i16>().ok())
            .unwrap_or(before.drive.throttle)
            .clamp(-1000, 1000);
        let steering = fields
            .get("steering")
            .and_then(|value| value.parse::<i16>().ok())
            .unwrap_or(before.drive.steering)
            .clamp(-1000, 1000);
        self.command.drive = ManualDrive { throttle, steering };

        let after = self.command;
        if after.mode != before.mode {
            self.push_event(&format!("mode {}", mode_name(after.mode)));
        }
        if after.armed != before.armed {
            self.push_event(if after.armed {
                "station armed"
            } else {
                "station disarmed"
            });
        }
        if after.drive != before.drive {
            self.push_event(&format!(
                "drive t={} s={}",
                after.drive.throttle, after.drive.steering
            ));
        }
    }

    fn set_fault(&mut self, fields: &HashMap<String, String>) {
        let before = self.command;
        if let Some(mode) = fields.get("mode").and_then(|value| parse_fault_mode(value)) {
            self.command.attack = mode;
        }
        if let Some(loss_percent) = fields.get("loss").and_then(|value| value.parse::<u8>().ok()) {
            self.command.loss_percent = loss_percent.min(100);
        }
        if let Some(delay_ms) = fields.get("delay").and_then(|value| value.parse::<u16>().ok()) {
            self.command.delay_ms = delay_ms.min(1000);
        }

        let after = self.command;
        if after.attack != before.attack
            || after.loss_percent != before.loss_percent
            || after.delay_ms != before.delay_ms
        {
            self.push_event(&format!(
                "fault {} loss={} delay={}ms",
                fault_name(after.attack),
                after.loss_percent,
                after.delay_ms
            ));
        }
    }

    fn estop(&mut self) {
        self.command.estop = true;
        self.command.armed = false;
        self.command.mode = Mode::Hold;
        self.command.attack = FaultMode::None;
        self.command.drive = ManualDrive::STOP;
        self.push_event("estop latched");
    }

    fn build_dashboard_command(&mut self) -> Option<heapless::Vec<u8, DASHBOARD_COMMAND_MAX_LEN>> {
        encode_dashboard_command(&self.command).ok()
    }

    fn ingest_station_report_bytes(&mut self, bytes: &[u8]) {
        let before = self.snapshot;
        match decode_station_report(bytes) {
            Ok(report) => self.apply_station_report(report, before),
            Err(error) => self.push_event(&format!("report rejected {error:?}")),
        }
    }

    fn apply_station_report(&mut self, report: StationReport, before: StationSnapshot) {
        self.snapshot = report.snapshot;
        self.authority = report.authority;
        self.wifi_ready = report.wifi_ready;
        self.wifi_error = report.wifi_error;
        self.wifi_stage = report.wifi_stage;

        if !before.telemetry_seen && self.snapshot.telemetry_seen {
            self.push_event("rover telemetry online");
        }
        if self.snapshot.rover.state != before.rover.state {
            self.push_event(&format!("rover {}", state_name(self.snapshot.rover.state)));
        }
        if self.snapshot.rover.status_code != before.rover.status_code {
            self.push_event(&format!(
                "status {}",
                status_code_name(self.snapshot.rover.status_code)
            ));
        }
        if self.snapshot.rover.threat_score > before.rover.threat_score
            && self.snapshot.rover.threat_score >= 30
        {
            self.push_event(&format!("threat {}", self.snapshot.rover.threat_score));
        }
    }

    fn telemetry_json(&self, channel_label: &str, secure_transport: bool) -> String {
        let snapshot = self.snapshot;
        let telemetry = snapshot.rover;
        let front_status = front_status_name(telemetry.front_distance_cm);
        let autonomy_action = autonomy_action_name(telemetry, snapshot.drive);
        let safety_note = safety_note(front_status, autonomy_action);
        format!(
            concat!(
                "{{",
                "\"state\":\"{}\",",
                "\"mode\":\"{}\",",
                "\"armed\":{},",
                "\"estop\":{},",
                "\"linkStatus\":\"{}\",",
                "\"statusCode\":\"{}\",",
                "\"threat\":{},",
                "\"frontDistanceCm\":{},",
                "\"frontStatus\":\"{}\",",
                "\"radarAngleDeg\":{},",
                "\"radarDistanceCm\":{},",
                "\"batteryMv\":{},",
                "\"lastSequence\":{},",
                "\"motorLeft\":{},",
                "\"motorRight\":{},",
                "\"autonomyAction\":\"{}\",",
                "\"safetyNote\":\"{}\",",
                "\"criticalThresholdCm\":{},",
                "\"stopThresholdCm\":{},",
                "\"clearThresholdCm\":{},",
                "\"fault\":\"{}\",",
                "\"faultEnabled\":{},",
                "\"lossPercent\":{},",
                "\"delayMs\":{},",
                "\"safeModeActive\":{},",
                "\"recoveryActive\":{},",
                "\"authority\":\"{}\",",
                "\"wifiReady\":{},",
                "\"wifiError\":{},",
                "\"wifiStage\":{},",
                "\"secureTransport\":{},",
                "\"channelLabel\":\"{}\",",
                "\"events\":{}",
                "}}"
            ),
            state_name(telemetry.state),
            mode_name(telemetry.mode),
            snapshot.armed,
            snapshot.estop,
            dashboard_link_name(snapshot.dashboard_link_status(self.now_ms())),
            status_code_name(telemetry.status_code),
            telemetry.threat_score,
            telemetry.front_distance_cm,
            front_status,
            telemetry.radar_angle_deg,
            telemetry.radar_distance_cm,
            telemetry.battery_mv,
            telemetry.last_sequence,
            snapshot.drive.throttle.saturating_add(snapshot.drive.steering).clamp(-1000, 1000),
            snapshot.drive.throttle.saturating_sub(snapshot.drive.steering).clamp(-1000, 1000),
            autonomy_action,
            safety_note,
            DASH_CRITICAL_THRESHOLD_CM,
            DASH_STOP_THRESHOLD_CM,
            DASH_CLEAR_THRESHOLD_CM,
            fault_name(snapshot.attack),
            snapshot.fault_config().enabled,
            snapshot.loss_percent,
            snapshot.delay_ms,
            telemetry.safe_mode_active,
            telemetry.recovery_active,
            authority_name(self.authority),
            self.wifi_ready,
            self.wifi_error,
            self.wifi_stage,
            secure_transport,
            channel_label,
            self.events_json()
        )
    }

    fn events_json(&self) -> String {
        let mut out = String::from("[");
        for (index, event) in self.events.iter().enumerate() {
            if index > 0 {
                out.push(',');
            }
            out.push('"');
            push_json_string(&mut out, event);
            out.push('"');
        }
        out.push(']');
        out
    }

    fn push_event(&mut self, event: &str) {
        if self.events.front().is_some_and(|last| last == event) {
            return;
        }

        self.events.push_front(event.to_string());
        while self.events.len() > MAX_EVENTS {
            self.events.pop_back();
        }
    }
}

fn parse_form(body: &str) -> HashMap<String, String> {
    let mut fields = HashMap::new();
    for pair in body.split('&') {
        if pair.is_empty() {
            continue;
        }

        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        fields.insert(percent_decode(key), percent_decode(value));
    }
    fields
}

fn percent_decode(value: &str) -> String {
    let mut out = String::new();
    let mut bytes = value.as_bytes().iter().copied();

    while let Some(byte) = bytes.next() {
        match byte {
            b'+' => out.push(' '),
            b'%' => {
                let high = bytes.next();
                let low = bytes.next();
                if let (Some(high), Some(low)) = (high, low) {
                    if let (Some(high), Some(low)) = (hex(high), hex(low)) {
                        out.push(char::from((high << 4) | low));
                    }
                }
            }
            _ => out.push(char::from(byte)),
        }
    }

    out
}

fn hex(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn parse_mode(value: &str) -> Option<Mode> {
    match value.to_ascii_uppercase().as_str() {
        "MANUAL" => Some(Mode::Manual),
        "PATROL" => Some(Mode::Patrol),
        "HOLD" | "READY" => Some(Mode::Hold),
        _ => None,
    }
}

fn parse_fault_mode(value: &str) -> Option<FaultMode> {
    match value.to_ascii_uppercase().as_str() {
        "NONE" => Some(FaultMode::None),
        "LOSS" => Some(FaultMode::Loss),
        "DELAY" => Some(FaultMode::Delay),
        "SPOOF" => Some(FaultMode::Spoof),
        "REPLAY" => Some(FaultMode::Replay),
        "FLOOD" => Some(FaultMode::Flood),
        _ => None,
    }
}

fn parse_bool(value: &str) -> Option<bool> {
    match value {
        "1" | "true" | "TRUE" | "on" | "ON" => Some(true),
        "0" | "false" | "FALSE" | "off" | "OFF" => Some(false),
        _ => None,
    }
}

fn mode_name(mode: Mode) -> &'static str {
    match mode {
        Mode::Manual => "MANUAL",
        Mode::Patrol => "PATROL",
        Mode::Hold => "HOLD",
    }
}

fn state_name(state: RoverState) -> &'static str {
    match state {
        RoverState::Boot => "BOOT",
        RoverState::Ready => "READY",
        RoverState::Manual => "MANUAL",
        RoverState::Patrol => "PATROL",
        RoverState::UnderAttack => "UNDER_ATTACK",
        RoverState::SafeMode => "SAFE_MODE",
        RoverState::Recovery => "RECOVERY",
    }
}

fn fault_name(mode: FaultMode) -> &'static str {
    match mode {
        FaultMode::None => "NONE",
        FaultMode::Loss => "LOSS",
        FaultMode::Delay => "DELAY",
        FaultMode::Spoof => "SPOOF",
        FaultMode::Replay => "REPLAY",
        FaultMode::Flood => "FLOOD",
    }
}

fn dashboard_link_name(status: DashboardLinkStatus) -> &'static str {
    match status {
        DashboardLinkStatus::TransportWaiting => "TRANSPORT_WAITING",
        DashboardLinkStatus::TransportError => "TRANSPORT_ERROR",
        DashboardLinkStatus::NoRover => "NO_ROVER",
        DashboardLinkStatus::Stale => "STALE",
        DashboardLinkStatus::NoSession => "NO_SESSION",
        DashboardLinkStatus::Healthy => "HEALTHY",
        DashboardLinkStatus::Degraded => "DEGRADED",
        DashboardLinkStatus::Lost => "LOST",
    }
}

fn authority_name(authority: AuthoritySource) -> &'static str {
    match authority {
        AuthoritySource::Local => "LOCAL",
        AuthoritySource::Remote => "REMOTE",
    }
}

fn status_code_name(status: rover_core::StatusCode) -> &'static str {
    match status {
        rover_core::StatusCode::Idle => "IDLE",
        rover_core::StatusCode::Holding => "HOLDING",
        rover_core::StatusCode::ManualControl => "MANUAL_CONTROL",
        rover_core::StatusCode::Patrolling => "PATROLLING",
        rover_core::StatusCode::ObstacleDetected => "OBSTACLE_DETECTED",
        rover_core::StatusCode::RadarScanning => "RADAR_SCANNING",
        rover_core::StatusCode::TurnChosen => "TURN_CHOSEN",
        rover_core::StatusCode::UnderAttack => "UNDER_ATTACK",
        rover_core::StatusCode::SafeMode => "SAFE_MODE",
        rover_core::StatusCode::Recovering => "RECOVERING",
    }
}

fn front_status_name(distance_cm: u16) -> &'static str {
    if distance_cm == 0 {
        "NO_ECHO"
    } else if distance_cm <= DASH_CRITICAL_THRESHOLD_CM {
        "CRITICAL"
    } else if distance_cm < DASH_STOP_THRESHOLD_CM {
        "BLOCKED"
    } else if distance_cm < DASH_CLEAR_THRESHOLD_CM {
        "NEAR"
    } else {
        "CLEAR"
    }
}

fn autonomy_action_name(telemetry: Telemetry, drive: ManualDrive) -> &'static str {
    let left = drive.throttle.saturating_add(drive.steering).clamp(-1000, 1000);
    let right = drive.throttle.saturating_sub(drive.steering).clamp(-1000, 1000);
    match telemetry.state {
        RoverState::SafeMode => "SAFE_STOP",
        RoverState::UnderAttack => "LIMITED",
        RoverState::Recovery => "RECOVERY",
        _ => {
            let status = front_status_name(telemetry.front_distance_cm);
            if matches!(status, "CRITICAL" | "BLOCKED") && (left > 0 || right > 0) {
                "FORWARD_BLOCKED"
            } else if left < 0 && right < 0 {
                "BACKOFF"
            } else if left > 0 && right > 0 {
                "GUARDED_FORWARD"
            } else if left != right {
                "TURN"
            } else if telemetry.mode == Mode::Patrol {
                "WATCHING"
            } else {
                "HOLD"
            }
        }
    }
}

fn safety_note(front_status: &str, action: &str) -> &'static str {
    match (front_status, action) {
        ("CRITICAL", _) => "Stop forward motion; reverse before scanning",
        ("BLOCKED", _) => "Obstacle inside stop zone",
        ("NEAR", "GUARDED_FORWARD") => "Forward speed limited by local guard",
        ("NO_ECHO", _) => "Front sensor has no echo",
        (_, "SAFE_STOP") => "Rover is in safe mode",
        (_, "LIMITED") => "Communication anomaly limiting motion",
        (_, "BACKOFF") => "Creating clearance before scan",
        (_, "TURN") => "Turning after scan decision",
        _ => "Path clear",
    }
}

fn push_json_string(out: &mut String, value: &str) {
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            _ => out.push(ch),
        }
    }
}

fn run_scenario() {
    let mut controller = RoverController::new(LinkPolicy::default());
    let mut now_ms = 0;

    println!("Secure rover station simulator");
    println!("scenario,state,action,threat,event,motor_left,motor_right");

    for seq in 1..=6 {
        now_ms += 100;
        send_scenario(
            "normal",
            command(seq, now_ms, Mode::Manual, 300, 0, FaultConfig::default()),
            now_ms,
            &mut controller,
        );
    }

    send_scenario(
        "replay",
        command(
            4,
            now_ms + 100,
            Mode::Manual,
            300,
            0,
            fault(FaultMode::Replay),
        ),
        now_ms + 100,
        &mut controller,
    );

    send_scenario(
        "sequence_gap",
        command(
            40,
            now_ms + 200,
            Mode::Manual,
            200,
            -100,
            fault(FaultMode::Loss),
        ),
        now_ms + 200,
        &mut controller,
    );

    for seq in 41..=46 {
        now_ms += 10;
        send_scenario(
            "flood",
            command(seq, now_ms, Mode::Manual, 600, 0, fault(FaultMode::Flood)),
            now_ms,
            &mut controller,
        );
    }

    let report = controller.tick(now_ms + 1000);
    print_scenario("timeout", report, controller.motors());

    send_scenario(
        "estop",
        CommandPacket::safe_stop(47, now_ms + 1100),
        now_ms + 1100,
        &mut controller,
    );
}

fn send_scenario(name: &str, packet: CommandPacket, now_ms: u32, controller: &mut RoverController) {
    let encoded = encode_control_packet(&packet);
    let report = match decode_control_packet(&encoded) {
        Ok(decoded) => controller.accept_packet(decoded, now_ms),
        Err(error) => controller.reject_packet(error),
    };
    print_scenario(name, report, controller.motors());
}

fn print_scenario(name: &str, report: rover_core::LinkReport, motors: MotorOutput) {
    println!(
        "{},{:?},{:?},{},{:?},{},{}",
        name,
        report.state,
        report.action,
        report.threat_score,
        report.event,
        motors.left,
        motors.right
    );
}

fn command(
    sequence: u32,
    tick_ms: u32,
    mode: Mode,
    throttle: i16,
    steering: i16,
    fault: FaultConfig,
) -> CommandPacket {
    CommandPacket {
        sequence,
        tick_ms,
        payload: ControlPayload {
            mode,
            flags: match mode {
                Mode::Hold => ControlFlags::HOLD,
                Mode::Manual => ControlFlags::ARM.with(ControlFlags::MANUAL),
                Mode::Patrol => ControlFlags::ARM.with(ControlFlags::PATROL),
            },
            drive: ManualDrive { throttle, steering },
            fault,
        },
    }
}

fn fault(mode: FaultMode) -> FaultConfig {
    FaultConfig {
        mode,
        enabled: true,
        loss_percent: if mode == FaultMode::Loss { 50 } else { 0 },
        delay_ms: if mode == FaultMode::Delay { 250 } else { 0 },
    }
}

#[allow(dead_code)]
fn _assert_send_sync(_: &(Telemetry, MotorOutput)) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_form_data() {
        let fields = parse_form("mode=PATROL&throttle=250&name=hello+world");

        assert_eq!(fields.get("mode").map(String::as_str), Some("PATROL"));
        assert_eq!(fields.get("throttle").map(String::as_str), Some("250"));
        assert_eq!(fields.get("name").map(String::as_str), Some("hello world"));
    }

    #[test]
    fn model_outputs_valid_telemetry_json() {
        let mut model = AppModel::new();
        model.set_transport_status(true, false);
        let _ = model.build_dashboard_command();
        let json = model.telemetry_json("HTTPS/TLS", true);

        assert!(json.contains("\"state\""));
        assert!(json.contains("\"events\""));
        assert!(json.contains("\"motorLeft\""));
    }

    #[test]
    fn estop_forces_safe_mode() {
        let mut model = AppModel::new();
        model.estop();
        let snapshot = model.command;

        assert!(snapshot.estop);
        assert!(!snapshot.armed);
        assert_eq!(snapshot.mode, Mode::Hold);
    }
}
