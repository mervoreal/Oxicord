//! JSON Lines shell around the offline bridge. Reads requests on stdin,
//! writes responses on stdout, and has no other input or output besides
//! startup diagnostics on stderr.

#![forbid(unsafe_code)]

use std::{
    error::Error,
    io::{self, BufRead, Write},
    path::PathBuf,
};

use oxicord_native_bridge::{Bridge, Response};

fn main() {
    if let Err(error) = run() {
        eprintln!("oxicord-native-bridge: {error}");
        std::process::exit(2);
    }
}

fn run() -> Result<(), Box<dyn Error>> {
    let mut fixture = None;
    let mut args = std::env::args().skip(1);

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--fixture" => {
                let path = args
                    .next()
                    .ok_or_else(|| "--fixture needs a path".to_owned())?;
                fixture = Some(PathBuf::from(path));
            }
            "-h" | "--help" => {
                print!("{}", help());
                return Ok(());
            }
            other => {
                return Err(format!("unknown argument {other}\n\n{}", help()).into());
            }
        }
    }

    let mut bridge = Bridge::new();
    if let Some(path) = fixture {
        let count = bridge.load_fixture(&path)?;
        eprintln!("loaded {count} fixture records from {}", path.display());
    }

    let stdin = io::stdin();
    let mut stdin = stdin.lock();
    let mut stdout = io::stdout().lock();
    let mut buffer = Vec::new();

    loop {
        buffer.clear();
        if stdin.read_until(b'\n', &mut buffer)? == 0 {
            break;
        }
        if is_blank(&buffer) {
            continue;
        }

        let response = bridge.handle_bytes(&buffer);
        if let Err(error) = write_response(&mut stdout, &response) {
            if error.kind() == io::ErrorKind::BrokenPipe {
                return Ok(());
            }
            return Err(error.into());
        }

        if response.closing == Some(true) {
            break;
        }
    }

    Ok(())
}

/// Blank lines, including a final line without a newline, are not requests.
fn is_blank(line: &[u8]) -> bool {
    line.iter().all(u8::is_ascii_whitespace)
}

fn write_response(stdout: &mut impl Write, response: &Response) -> io::Result<()> {
    serde_json::to_writer(&mut *stdout, response)?;
    stdout.write_all(b"\n")?;
    stdout.flush()
}

fn help() -> &'static str {
    "\
oxicord-native-bridge - offline fixture bridge for the Svelte frontend

Reads one JSON request per line from stdin and writes one JSON response per
line to stdout. It never signs in, never opens a socket and never reads the
credential store.

Usage:
  oxicord-native-bridge [--fixture <path>]

Options:
  --fixture <path>  Load fixture JSON Lines before serving requests.
  -h, --help        Show this help.

Commands:
  {\"id\":1,\"command\":\"snapshot\"}
  {\"id\":2,\"command\":\"selectGuild\",\"guildId\":\"100\"}
  {\"id\":3,\"command\":\"selectGuild\",\"guildId\":null}
  {\"id\":4,\"command\":\"selectChannel\",\"channelId\":\"11\"}
  {\"id\":5,\"command\":\"quit\"}
"
}
