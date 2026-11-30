//! starcli - a live ASCII constellation of servers.
//!
//! Each host is drawn as a star, scattered arbitrarily across a randomly
//! generated space backdrop. Reachable servers blaze and twinkle; unreachable
//! ones stay dim specks. Links between hosts are animated with travelling
//! packets (toggleable). Everything is regenerated each frame, so the art is
//! never static.

mod probe;
mod render;
mod terminal;

use std::collections::HashSet;
use std::env;
use std::fs;
use std::io::{self, Write};
use std::process::ExitCode;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Used when no hosts are supplied on the command line.
const DEMO_HOSTS: &[&str] = &[
    "1.1.1.1",
    "8.8.8.8",
    "github.com",
    "cloudflare.com",
    "192.0.2.1", // TEST-NET-1: usually unreachable, shows off a dim star
];

const MAX_HOSTS: usize = 32;

enum Parsed {
    Run(Config),
    Help,
    Version,
}

struct Config {
    hosts: Vec<String>,
    interval: Duration,
    probe_every: Duration,
    probe_cfg: probe::Config,
    once: bool,
    frames: Option<u64>,
    packets: bool,
    comets: bool,
    info: bool,
    seed: u64,
}

fn main() -> ExitCode {
    match parse_args() {
        Ok(Parsed::Help) => {
            print_help();
            ExitCode::SUCCESS
        }
        Ok(Parsed::Version) => {
            println!("starcli {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Ok(Parsed::Run(cfg)) => match run(cfg) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("starcli: {e}");
                ExitCode::from(1)
            }
        },
        Err(e) => {
            eprintln!("starcli: {e}");
            eprintln!("Try 'starcli --help' for usage.");
            ExitCode::from(2)
        }
    }
}

fn parse_args() -> Result<Parsed, String> {
    let mut hosts: Vec<String> = Vec::new();
    let mut file: Option<String> = None;
    let mut interval = Duration::from_millis(250);
    let mut probe_every = Duration::from_secs(3);
    let mut timeout_ms: u64 = 1500;
    let mut tcp_port: Option<u16> = None;
    let mut once = false;
    let mut frames: Option<u64> = None;
    let mut packets = false;
    let mut comets = false;
    let mut info = false;
    let mut seed: Option<u64> = None;

    let mut args = env::args().skip(1).peekable();

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => return Ok(Parsed::Help),
            "-V" | "--version" => return Ok(Parsed::Version),
            "-i" | "--interval" => {
                let value = next_arg(&mut args, "--interval")?;
                interval = parse_seconds(&value, "--interval")?;
            }
            "--probe-every" => {
                let value = next_arg(&mut args, "--probe-every")?;
                probe_every = parse_seconds(&value, "--probe-every")?;
            }
            "-t" | "--timeout" => {
                let value = next_arg(&mut args, "--timeout")?;
                timeout_ms = value
                    .parse::<u64>()
                    .map_err(|_| format!("invalid milliseconds for --timeout: {value}"))?
                    .max(1);
            }
            "--tcp" => {
                let mut port = 443u16;
                let consume = match args.peek() {
                    Some(next) => !next.starts_with('-') && next.parse::<u16>().is_ok(),
                    None => false,
                };
                if consume {
                    port = args.next().unwrap().parse().unwrap();
                }
                tcp_port = Some(port);
            }
            "--once" => once = true,
            "--no-packets" => packets = false,
            "--packets" => packets = true,
            "--comets" => comets = true,
            "--no-comets" => comets = false,
            "--info" => info = true,
            "--no-info" => info = false,
            "--seed" => {
                let value = next_arg(&mut args, "--seed")?;
                seed = Some(
                    value
                        .parse::<u64>()
                        .map_err(|_| format!("invalid seed: {value}"))?,
                );
            }
            "--frames" => {
                let value = next_arg(&mut args, "--frames")?;
                frames = Some(
                    value
                        .parse::<u64>()
                        .map_err(|_| format!("invalid frame count: {value}"))?
                        .max(1),
                );
            }
            "-f" | "--file" => {
                file = Some(next_arg(&mut args, "--file")?);
            }
            "--" => {
                for host in args.by_ref() {
                    hosts.push(host);
                }
            }
            s if s.starts_with("--tcp=") => {
                let value = &s["--tcp=".len()..];
                let port: u16 = value
                    .parse()
                    .map_err(|_| format!("invalid TCP port: {value}"))?;
                tcp_port = Some(port);
            }
            s if s.starts_with("--seed=") => {
                let value = &s["--seed=".len()..];
                seed = Some(value.parse().map_err(|_| format!("invalid seed: {value}"))?);
            }
            s if s.starts_with('-') && s != "-" => {
                return Err(format!("unknown option '{s}'"));
            }
            _ => hosts.push(arg),
        }
    }

    if let Some(path) = file {
        let text =
            fs::read_to_string(&path).map_err(|e| format!("cannot read host file '{path}': {e}"))?;
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            hosts.push(line.to_string());
        }
    }

    // De-duplicate while preserving order (case-insensitive).
    let mut seen = HashSet::new();
    hosts.retain(|h| seen.insert(h.to_ascii_lowercase()));

    if hosts.is_empty() {
        hosts.extend(DEMO_HOSTS.iter().map(|h| h.to_string()));
    }
    if hosts.len() > MAX_HOSTS {
        return Err(format!(
            "too many hosts ({}); the constellation supports at most {MAX_HOSTS}",
            hosts.len()
        ));
    }

    Ok(Parsed::Run(Config {
        hosts,
        interval,
        probe_every,
        probe_cfg: probe::Config {
            tcp_port,
            timeout_ms,
        },
        once,
        frames,
        packets,
        comets,
        info,
        seed: seed.unwrap_or_else(random_seed),
    }))
}

/// Fresh sky per launch: mix the clock with the process id.
fn random_seed() -> u64 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x5EED);
    let pid = std::process::id() as u64;
    let mixed = nanos ^ pid.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    mixed.max(1)
}

fn next_arg<I: Iterator<Item = String>>(args: &mut I, flag: &str) -> Result<String, String> {
    args.next()
        .ok_or_else(|| format!("missing value for {flag}"))
}

fn parse_seconds(value: &str, flag: &str) -> Result<Duration, String> {
    let secs: f64 = value
        .parse()
        .map_err(|_| format!("invalid number for {flag}: {value}"))?;
    if !secs.is_finite() || secs <= 0.0 {
        return Err(format!("{flag} must be a positive number"));
    }
    let ms = (secs * 1000.0).round().clamp(20.0, 86_400_000.0) as u64;
    Ok(Duration::from_millis(ms))
}

fn run(cfg: Config) -> Result<(), String> {
    if cfg.once {
        run_once(&cfg)
    } else {
        run_stream(cfg)
    }
}

fn run_once(cfg: &Config) -> Result<(), String> {
    let pcfg = &cfg.probe_cfg;
    let states: Vec<render::ServerStat> = thread::scope(|scope| {
        let handles: Vec<_> = cfg
            .hosts
            .iter()
            .map(|host| scope.spawn(move || probe::probe(host, pcfg)))
            .collect();
        handles
            .into_iter()
            .map(|handle| {
                let online = handle.join().unwrap_or(false);
                render::ServerStat {
                    online: Some(online),
                    up: if online { 1 } else { 0 },
                    total: 1,
                }
            })
            .collect()
    });

    let (cols, rows) = terminal::size().unwrap_or((100, 32));
    let meta = render::Meta {
        mode: mode_label(cfg),
        interval_ms: cfg.interval.as_millis() as u64,
        probe_every: cfg.probe_every.as_secs_f64(),
        packets: cfg.packets,
        comets: cfg.comets,
        info: cfg.info,
        seed: cfg.seed,
    };
    let mut engine = render::Engine::new(cfg.seed);
    let frame = engine.render(&cfg.hosts, &states, 0, cols, rows, &meta);
    println!("{frame}");
    Ok(())
}

fn run_stream(cfg: Config) -> Result<(), String> {
    let (tx, rx) = mpsc::channel::<(usize, bool)>();
    for (index, host) in cfg.hosts.iter().cloned().enumerate() {
        let tx = tx.clone();
        let probe_cfg = cfg.probe_cfg.clone();
        let probe_every = cfg.probe_every;
        thread::spawn(move || {
            // Stagger first probes so they do not all fire at once.
            thread::sleep(Duration::from_millis(index as u64 * 60));
            loop {
                let online = probe::probe(&host, &probe_cfg);
                if tx.send((index, online)).is_err() {
                    break;
                }
                thread::sleep(probe_every);
            }
        });
    }
    drop(tx);

    let mut states: Vec<render::ServerStat> = cfg
        .hosts
        .iter()
        .map(|_| render::ServerStat {
            online: None,
            up: 0,
            total: 0,
        })
        .collect();

    let mode = mode_label(&cfg);
    let interval = cfg.interval;
    let interval_ms = cfg.interval.as_millis() as u64;
    let probe_every_secs = cfg.probe_every.as_secs_f64();
    let frame_limit = cfg.frames;
    let packets = cfg.packets;
    let comets = cfg.comets;
    let info = cfg.info;
    let seed = cfg.seed;
    let mut engine = render::Engine::new(seed);
    let mut tick: u64 = 0;

    // Repaint in place only on a real console; otherwise (piped or recorded
    // output) each frame is printed on its own so nothing gets overwritten.
    let repaint = terminal::is_console() && frame_limit.is_none();
    if repaint {
        let (_, rows) = terminal::size().unwrap_or((100, 32));
        print!("{}", "\n".repeat(rows));
        let _ = io::stdout().flush();
        terminal::home();
    }

    loop {
        while let Ok((index, online)) = rx.try_recv() {
            if let Some(state) = states.get_mut(index) {
                state.online = Some(online);
                state.total += 1;
                if online {
                    state.up += 1;
                }
            }
        }

        let (cols, rows) = terminal::size().unwrap_or((100, 32));
        let meta = render::Meta {
            mode: mode.clone(),
            interval_ms,
            probe_every: probe_every_secs,
            packets,
            comets,
            info,
            seed,
        };
        let frame = engine.render(&cfg.hosts, &states, tick, cols, rows, &meta);

        let mut out = io::stdout().lock();
        if repaint {
            terminal::home();
            out.write_all(frame.as_bytes())
                .map_err(|e| format!("cannot write to stdout: {e}"))?;
        } else {
            let block = format!("{frame}\r\n");
            out.write_all(block.as_bytes())
                .map_err(|e| format!("cannot write to stdout: {e}"))?;
        }
        out.flush()
            .map_err(|e| format!("cannot flush stdout: {e}"))?;
        drop(out);

        tick = tick.wrapping_add(1);
        if let Some(limit) = frame_limit {
            if tick >= limit {
                println!();
                return Ok(());
            }
        }
        thread::sleep(interval);
    }
}

fn mode_label(cfg: &Config) -> String {
    match cfg.probe_cfg.tcp_port {
        Some(port) => format!("tcp/{port}"),
        None => "icmp ping".to_string(),
    }
}

fn print_help() {
    println!(
        "starcli {} - an ASCII constellation of servers\n\
         \n\
         Hosts are scattered arbitrarily across a randomly generated space\n\
         backdrop. Reachable servers blaze and twinkle, unreachable ones stay\n\
         dim ('.' or \"'\"), and links run between them.\n\
         By default the sky is just the sky: add --info for the text readout,\n\
         --packets for moving packets and --comets for the occasional comet.\n\
         Redraws continuously; press Ctrl+C to quit.\n\
         \n\
         USAGE:\n\
         \x20 starcli [OPTIONS] [HOST]...\n\
         \n\
         ARGS:\n\
         \x20 HOST...                 Hosts to probe; 'host:port' overrides the TCP port.\n\
         \x20                         With no hosts, a small demo constellation is shown.\n\
         \n\
         OPTIONS:\n\
         \x20 -f, --file <PATH>         Read hosts from a file (one per line, '#' comments)\n\
         \x20 -i, --interval <SEC>       Redraw/flicker interval (default 0.25)\n\
         \x20     --probe-every <SEC>    Seconds between probes of the same host (default 3)\n\
         \x20 -t, --timeout <MS>         Probe timeout in milliseconds (default 1500)\n\
         \x20     --tcp [PORT]           Probe with a TCP connect instead of ICMP (default 443)\n\
         \x20     --no-packets           Off by default; --packets turns them on\n\
         \x20     --comets               Rare flying comets across the sky\n\
         \x20     --info                 Show the host legend, labels and status footer\n\
         \x20     --seed <N>             Reuse a sky layout: same stars, same backdrop\n\
         \x20     --once                 Probe once, print a single frame, and exit\n\
         \x20     --frames <N>           Render N frames, then exit (useful for testing)\n\
         \x20 -h, --help                 Show this help\n\
         \x20 -V, --version              Show the version\n\
         \n\
         EXAMPLES:\n\
         \x20 starcli github.com 1.1.1.1 192.0.2.1\n\
         \x20 starcli --tcp 443 github.com:443 cloudflare.com:443\n\
         \x20 starcli --file hosts.txt --interval 0.5\n\
         \x20 starcli --info --packets github.com 1.1.1.1\n\
         \x20 starcli --comets --seed 42 --once",
        env!("CARGO_PKG_VERSION")
    );
}
