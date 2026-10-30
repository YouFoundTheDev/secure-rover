use rover_core::{
    decode_command_packet, encode_command_packet, CommandPacket, FaultConfig, FaultMode,
    LinkPolicy, ManualDrive, Mode, MotorOutput, PacketError, RoverController, RoverState,
    Telemetry, ThreatEvent,
};
use rustls::{
    pki_types::{CertificateDer, PrivateKeyDer},
    ServerConfig, ServerConnection, StreamOwned,
};
use std::{
    collections::{HashMap, VecDeque},
    env, fs,
    io::{self, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

const HTTP_ADDRESS: &str = "127.0.0.1:8787";
const HTTPS_ADDRESS: &str = "127.0.0.1:8443";
const MAX_EVENTS: usize = 80;
const DASH_CRITICAL_THRESHOLD_CM: u16 = 14;
const DASH_STOP_THRESHOLD_CM: u16 = 24;
const DASH_CLEAR_THRESHOLD_CM: u16 = 38;

fn main() -> io::Result<()> {
    let options = ServerOptions::parse(env::args().skip(1))?;

    if options.scenario {
        run_scenario();
        return Ok(());
    }

    let app = Arc::new(Mutex::new(AppModel::new()));
    spawn_rover_loop(Arc::clone(&app));

    match options.mode {
        ServerMode::Http => run_http(app, &options.address)?,
        ServerMode::Https {
            cert_path,
            key_path,
        } => run_https(app, &options.address, &cert_path, &key_path)?,
    }

    Ok(())
}

fn run_http(app: Arc<Mutex<AppModel>>, address: &str) -> io::Result<()> {
    let listener = TcpListener::bind(address)?;
    println!("Secure rover control station running at http://{address}");
    println!("Open dashboard: http://{address}/");
    println!("Scenario smoke test: cargo run -p station-sim -- --scenario");

    for stream in listener.incoming() {
        match stream {
            Ok(mut stream) => {
                let app = Arc::clone(&app);
                thread::spawn(move || {
                    if let Err(error) = handle_connection(&mut stream, app) {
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
    app: Arc<Mutex<AppModel>>,
    address: &str,
    cert_path: &Path,
    key_path: &Path,
) -> io::Result<()> {
    let tls_config = Arc::new(load_tls_config(cert_path, key_path)?);
    let listener = TcpListener::bind(address)?;

    println!("Secure rover control station running at https://{address}");
    println!("Open dashboard: https://{address}/");
    println!("Using certificate: {}", cert_path.display());

    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                let app = Arc::clone(&app);
                let tls_config = Arc::clone(&tls_config);
                thread::spawn(move || {
                    if let Err(error) = handle_tls_connection(stream, tls_config, app) {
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

fn spawn_rover_loop(app: Arc<Mutex<AppModel>>) {
    thread::spawn(move || loop {
        {
            let mut model = app.lock().expect("station model mutex poisoned");
            model.tick();
        }
        thread::sleep(Duration::from_millis(100));
    });
}

fn handle_tls_connection(
    stream: TcpStream,
    config: Arc<ServerConfig>,
    app: Arc<Mutex<AppModel>>,
) -> io::Result<()> {
    let connection = ServerConnection::new(config)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    let mut tls_stream = StreamOwned::new(connection, stream);
    handle_connection(&mut tls_stream, app)
}

fn handle_connection<S>(stream: &mut S, app: Arc<Mutex<AppModel>>) -> io::Result<()>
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
            )?;
            return Ok(());
        }
    };

    match (parsed.method.as_str(), parsed.path.as_str()) {
        ("GET", "/") | ("GET", "/index.html") => serve_file(stream, "dashboard/static/index.html"),
        ("GET", "/styles.css") => serve_file(stream, "dashboard/static/styles.css"),
        ("GET", "/app.js") => serve_file(stream, "dashboard/static/app.js"),
        ("GET", "/api/telemetry") => {
            let body = app
                .lock()
                .expect("station model mutex poisoned")
                .telemetry_json();
            write_response(
                stream,
                200,
                "OK",
                "application/json; charset=utf-8",
                body.as_bytes(),
            )
        }
        ("GET", "/api/events") => {
            let body = app
                .lock()
                .expect("station model mutex poisoned")
                .events_json();
            write_response(
                stream,
                200,
                "OK",
                "application/json; charset=utf-8",
                body.as_bytes(),
            )
        }
        ("POST", "/api/command") => {
            let fields = parse_form(parsed.body);
            let mut model = app.lock().expect("station model mutex poisoned");
            model.set_command(&fields);
            write_json_ok(stream)
        }
        ("POST", "/api/fault") => {
            let fields = parse_form(parsed.body);
            let mut model = app.lock().expect("station model mutex poisoned");
            model.set_fault(&fields);
            write_json_ok(stream)
        }
        ("POST", "/api/estop") => {
            let mut model = app.lock().expect("station model mutex poisoned");
            model.estop();
            write_json_ok(stream)
        }
        ("POST", "/api/reset") => {
            let mut model = app.lock().expect("station model mutex poisoned");
            model.reset();
            write_json_ok(stream)
        }
        _ => write_response(
            stream,
            404,
            "Not Found",
            "text/plain; charset=utf-8",
            b"not found",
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

fn serve_file<S>(stream: &mut S, path: &str) -> io::Result<()>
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
        Ok(bytes) => write_response(stream, 200, "OK", mime, &bytes),
        Err(_) => write_response(
            stream,
            404,
            "Not Found",
            "text/plain; charset=utf-8",
            b"missing static file",
        ),
    }
}

fn write_json_ok<S>(stream: &mut S) -> io::Result<()>
where
    S: Write,
{
    write_response(
        stream,
        200,
        "OK",
        "application/json; charset=utf-8",
        br#"{"ok":true}"#,
    )
}

fn write_response<S>(
    stream: &mut S,
    status: u16,
    reason: &str,
    content_type: &str,
    body: &[u8],
) -> io::Result<()>
where
    S: Write,
{
    write!(
        stream,
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    )?;
    stream.write_all(body)
}

#[derive(Debug)]
struct ServerOptions {
    scenario: bool,
    address: String,
    mode: ServerMode,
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
        "station-sim options:\n  --scenario\n  --https --cert <path> --key <path>\n  --addr <host:port>"
    );
}

struct Request<'a> {
    method: String,
    path: String,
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

        Some(Self { method, path, body })
    }
}

struct AppModel {
    controller: RoverController,
    sequence: u32,
    started: Instant,
    mode: Mode,
    drive: ManualDrive,
    fault: FaultConfig,
    last_packet: Option<CommandPacket>,
    delayed: VecDeque<(u32, CommandPacket)>,
    events: VecDeque<String>,
    rng: SimpleRng,
    tick_count: u64,
}

impl AppModel {
    fn new() -> Self {
        let mut model = Self {
            controller: RoverController::new(LinkPolicy::default()),
            sequence: 0,
            started: Instant::now(),
            mode: Mode::Manual,
            drive: ManualDrive::STOP,
            fault: FaultConfig::default(),
            last_packet: None,
            delayed: VecDeque::new(),
            events: VecDeque::new(),
            rng: SimpleRng::new(0xC0DE_1221),
            tick_count: 0,
        };
        model.push_event("station boot");
        model
    }

    fn reset(&mut self) {
        *self = Self::new();
        self.push_event("reset");
    }

    fn now_ms(&self) -> u32 {
        self.started.elapsed().as_millis().min(u128::from(u32::MAX)) as u32
    }

    fn set_command(&mut self, fields: &HashMap<String, String>) {
        if let Some(mode) = fields.get("mode").and_then(|value| parse_mode(value)) {
            if mode != self.mode {
                self.mode = mode;
                self.push_event(&format!("mode {}", mode_name(mode)));
            }
        }

        let throttle = fields
            .get("throttle")
            .and_then(|value| value.parse::<i16>().ok())
            .unwrap_or(self.drive.throttle)
            .clamp(-1000, 1000);
        let steering = fields
            .get("steering")
            .and_then(|value| value.parse::<i16>().ok())
            .unwrap_or(self.drive.steering)
            .clamp(-1000, 1000);

        let next_drive = ManualDrive { throttle, steering };
        if next_drive != self.drive {
            self.drive = next_drive;
            self.push_event(&format!("drive t={} s={}", throttle, steering));
        }
    }

    fn set_fault(&mut self, fields: &HashMap<String, String>) {
        let mode = fields
            .get("mode")
            .and_then(|value| parse_fault_mode(value))
            .unwrap_or(self.fault.mode);
        let loss_percent = fields
            .get("loss")
            .and_then(|value| value.parse::<u8>().ok())
            .unwrap_or(self.fault.loss_percent)
            .min(100);
        let delay_ms = fields
            .get("delay")
            .and_then(|value| value.parse::<u16>().ok())
            .unwrap_or(self.fault.delay_ms)
            .min(2000);

        self.fault = FaultConfig {
            mode,
            enabled: mode != FaultMode::None,
            loss_percent,
            delay_ms,
        };
        self.push_event(&format!(
            "fault {} loss={} delay={}ms",
            fault_name(mode),
            loss_percent,
            delay_ms
        ));
    }

    fn estop(&mut self) {
        self.sequence = self.sequence.wrapping_add(1);
        let now_ms = self.now_ms();
        let packet = CommandPacket::safe_stop(self.sequence, now_ms);
        let report = self.deliver("estop", packet, now_ms);
        self.push_report("estop", report);
    }

    fn tick(&mut self) {
        let now_ms = self.now_ms();
        self.tick_count = self.tick_count.wrapping_add(1);
        self.sequence = self.sequence.wrapping_add(1);

        let packet = CommandPacket {
            sequence: self.sequence,
            tick_ms: now_ms,
            mode: self.mode,
            drive: self.drive,
            estop: false,
            fault: self.fault,
        };

        self.apply_fault(packet, now_ms);

        while let Some((due_ms, _)) = self.delayed.front() {
            if *due_ms > now_ms {
                break;
            }
            let (_, delayed_packet) = self.delayed.pop_front().expect("front checked");
            let report = self.deliver("delayed", delayed_packet, now_ms);
            self.push_report("delayed", report);
        }

        let report = self.controller.tick(now_ms);
        if report.event.is_some() {
            self.push_report("tick", report);
        }
    }

    fn apply_fault(&mut self, packet: CommandPacket, now_ms: u32) {
        if !self.fault.enabled {
            let report = self.deliver("normal", packet, now_ms);
            self.push_report("normal", report);
            return;
        }

        match self.fault.mode {
            FaultMode::None => {
                let report = self.deliver("normal", packet, now_ms);
                self.push_report("normal", report);
            }
            FaultMode::Loss => {
                if self.rng.percent() < self.fault.loss_percent {
                    self.push_event("packet loss");
                } else {
                    let report = self.deliver("loss-pass", packet, now_ms);
                    self.push_report("loss-pass", report);
                }
            }
            FaultMode::Delay => {
                let delay_ms = u32::from(self.fault.delay_ms.max(100));
                self.delayed
                    .push_back((now_ms.saturating_add(delay_ms), packet));
                self.push_event(&format!("packet delayed {}ms", delay_ms));
            }
            FaultMode::Spoof => {
                if self.tick_count % 3 == 0 {
                    let report = self.controller.reject_packet(PacketError::InvalidPayload);
                    self.push_report("spoof", report);
                } else {
                    let report = self.deliver("spoof-pass", packet, now_ms);
                    self.push_report("spoof-pass", report);
                }
            }
            FaultMode::Replay => {
                if self.tick_count % 3 == 0 {
                    if let Some(replay) = self.last_packet {
                        let report = self.deliver("replay", replay, now_ms);
                        self.push_report("replay", report);
                    }
                } else {
                    let report = self.deliver("replay-pass", packet, now_ms);
                    self.push_report("replay-pass", report);
                }
            }
            FaultMode::Flood => {
                let report = self.deliver("flood", packet, now_ms);
                self.push_report("flood", report);

                for offset in 1..=2 {
                    self.sequence = self.sequence.wrapping_add(1);
                    let burst = CommandPacket {
                        sequence: self.sequence,
                        tick_ms: now_ms + offset,
                        mode: self.mode,
                        drive: self.drive,
                        estop: false,
                        fault: self.fault,
                    };
                    let report = self.deliver("flood-burst", burst, now_ms + offset);
                    self.push_report("flood-burst", report);
                }
            }
        }
    }

    fn deliver(
        &mut self,
        _source: &str,
        packet: CommandPacket,
        now_ms: u32,
    ) -> rover_core::LinkReport {
        let encoded = encode_command_packet(&packet);
        let report = match decode_command_packet(&encoded) {
            Ok(decoded) => {
                self.last_packet = Some(decoded);
                self.controller.accept_packet(decoded, now_ms)
            }
            Err(error) => self.controller.reject_packet(error),
        };

        report
    }

    fn telemetry_json(&self) -> String {
        let telemetry = self.controller.telemetry();
        let motors = self.controller.motors();
        let front_status = front_status_name(telemetry.front_distance_cm);
        let autonomy_action = autonomy_action_name(telemetry, motors);
        let safety_note = safety_note(front_status, autonomy_action);
        format!(
            concat!(
                "{{",
                "\"state\":\"{}\",",
                "\"mode\":\"{}\",",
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
                "\"events\":{}",
                "}}"
            ),
            state_name(telemetry.state),
            mode_name(telemetry.mode),
            telemetry.threat_score,
            telemetry.front_distance_cm,
            front_status,
            telemetry.radar_angle_deg,
            telemetry.radar_distance_cm,
            telemetry.battery_mv,
            telemetry.last_sequence,
            motors.left,
            motors.right,
            autonomy_action,
            safety_note,
            DASH_CRITICAL_THRESHOLD_CM,
            DASH_STOP_THRESHOLD_CM,
            DASH_CLEAR_THRESHOLD_CM,
            fault_name(self.fault.mode),
            self.fault.enabled,
            self.fault.loss_percent,
            self.fault.delay_ms,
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

    fn push_report(&mut self, label: &str, report: rover_core::LinkReport) {
        if let Some(event) = report.event {
            self.push_event(&format_report_event(label, event, report.state));
        }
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

#[derive(Clone, Copy)]
struct SimpleRng {
    state: u32,
}

impl SimpleRng {
    fn new(seed: u32) -> Self {
        Self { state: seed }
    }

    fn next(&mut self) -> u32 {
        self.state = self
            .state
            .wrapping_mul(1_664_525)
            .wrapping_add(1_013_904_223);
        self.state
    }

    fn percent(&mut self) -> u8 {
        (self.next() % 100) as u8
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

fn autonomy_action_name(telemetry: Telemetry, motors: MotorOutput) -> &'static str {
    match telemetry.state {
        RoverState::SafeMode => "SAFE_STOP",
        RoverState::UnderAttack => "LIMITED",
        RoverState::Recovery => "RECOVERY",
        _ => {
            let status = front_status_name(telemetry.front_distance_cm);
            if matches!(status, "CRITICAL" | "BLOCKED") && (motors.left > 0 || motors.right > 0) {
                "FORWARD_BLOCKED"
            } else if motors.left < 0 && motors.right < 0 {
                "BACKOFF"
            } else if motors.left > 0 && motors.right > 0 {
                "GUARDED_FORWARD"
            } else if motors.left != motors.right {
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

fn format_report_event(label: &str, event: ThreatEvent, state: RoverState) -> String {
    let message = match event {
        ThreatEvent::PacketError(error) => format!("Malformed packet ({error:?})"),
        ThreatEvent::Replay => "Replay rejected".to_string(),
        ThreatEvent::SequenceGap => "Sequence gap detected".to_string(),
        ThreatEvent::CommandFlood => "Command flood limited".to_string(),
        ThreatEvent::TickSkew => "Packet tick rejected".to_string(),
        ThreatEvent::Timeout => "Link timeout".to_string(),
        ThreatEvent::EmergencyStop => "Emergency stop".to_string(),
    };
    let source = match label {
        "flood-burst" => "flood",
        "loss-pass" => "loss",
        "spoof-pass" => "spoof",
        "replay-pass" => "replay",
        other => other,
    };

    format!(
        "{message} [{source}] -> {}",
        state_name(state).replace('_', " ")
    )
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
    let encoded = encode_command_packet(&packet);
    let report = match decode_command_packet(&encoded) {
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
        mode,
        drive: ManualDrive { throttle, steering },
        estop: false,
        fault,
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
        model.tick();
        let json = model.telemetry_json();

        assert!(json.contains("\"state\""));
        assert!(json.contains("\"events\""));
        assert!(json.contains("\"motorLeft\""));
    }

    #[test]
    fn estop_forces_safe_mode() {
        let mut model = AppModel::new();
        model.estop();
        let telemetry = model.controller.telemetry();

        assert_eq!(telemetry.state, RoverState::SafeMode);
        assert_eq!(model.controller.motors(), MotorOutput::STOP);
    }
}
