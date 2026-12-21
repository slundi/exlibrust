//! Hand-offs to the desktop: web links opened by the default program, text
//! copied to the clipboard (a clipboard program, and the terminal through
//! OSC 52, which also works over SSH), mouse reporting on and off.

use std::{
    env,
    io::{self, Write},
    process::{Command, Stdio},
};

/// Mouse reporting: button presses and the wheel (1000), SGR coordinates
/// (1006). Motion is not asked for, so moving the mouse costs nothing.
const MOUSE_ON: &str = "\x1b[?1000h\x1b[?1006h";
/// Mouse reporting off.
const MOUSE_OFF: &str = "\x1b[?1006l\x1b[?1000l";

/// Turns terminal mouse reporting on or off.
pub fn set_mouse(out: &mut impl Write, on: bool) -> io::Result<()> {
    out.write_all(if on { MOUSE_ON } else { MOUSE_OFF }.as_bytes())?;
    out.flush()
}

/// Turns mouse reporting off on stdout (after a panic, the terminal must
/// not keep reporting clicks as text).
pub fn release_mouse() {
    if let Err(error) = set_mouse(&mut io::stdout(), false) {
        log::warn!("cannot turn the mouse off: {error}");
    }
}

/// Program opening URLs on this system.
const fn opener() -> &'static str {
    if cfg!(target_os = "macos") {
        "open"
    } else if cfg!(windows) {
        "explorer"
    } else {
        "xdg-open"
    }
}

/// Opens `url` with the default program; waits for the opener (not the
/// browser). The URL is one argument, never seen by a shell.
pub fn open_url(url: &str) -> io::Result<()> {
    let status = Command::new(opener())
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    // explorer.exe reports failure even when it opened the URL.
    if status.success() || cfg!(windows) {
        Ok(())
    } else {
        Err(io::Error::other(format!("{} failed ({status})", opener())))
    }
}

/// A clipboard program and its arguments.
type Program = (&'static str, &'static [&'static str]);

/// Clipboard programs worth trying, best first; `has_variable` tells
/// whether an environment variable is set.
fn clipboard_programs(has_variable: impl Fn(&str) -> bool) -> Vec<Program> {
    if cfg!(target_os = "macos") {
        return vec![("pbcopy", &[])];
    }
    if cfg!(windows) {
        return vec![("clip", &[])];
    }
    let mut programs: Vec<Program> = Vec::new();
    if has_variable("WAYLAND_DISPLAY") {
        programs.push(("wl-copy", &[]));
    }
    if has_variable("DISPLAY") {
        programs.push(("xclip", &["-selection", "clipboard"]));
        programs.push(("xsel", &["--clipboard", "--input"]));
    }
    programs
}

/// Copies `text` with the first clipboard program found; `None` when there
/// is none (the terminal still got it through OSC 52).
pub fn copy(text: &str) -> io::Result<Option<&'static str>> {
    let programs =
        clipboard_programs(|name| env::var_os(name).is_some_and(|value| !value.is_empty()));
    for (program, arguments) in programs {
        match pipe_to(program, arguments, text) {
            Ok(()) => return Ok(Some(program)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    Ok(None)
}

/// Runs `program` with `text` on its standard input. Its output goes
/// nowhere: the terminal belongs to the UI.
fn pipe_to(program: &str, arguments: &[&str], text: &str) -> io::Result<()> {
    let mut child = Command::new(program)
        .args(arguments)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    // Dropping the pipe closes it: the program sees the end of its input.
    let written = child
        .stdin
        .take()
        .map_or(Ok(()), |mut input| input.write_all(text.as_bytes()));
    let status = child.wait()?;
    written?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!("{program} failed ({status})")))
    }
}

/// Sends `text` to the terminal's clipboard (OSC 52).
pub fn write_osc52(out: &mut impl Write, text: &str) -> io::Result<()> {
    out.write_all(osc52(text).as_bytes())?;
    out.flush()
}

/// OSC 52 sequence setting the clipboard to `text`.
fn osc52(text: &str) -> String {
    format!("\x1b]52;c;{}\x07", base64(text.as_bytes()))
}

/// Standard base64 with padding.
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut encoded = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let group = chunk.iter().enumerate().fold(0u32, |group, (index, byte)| {
            group | u32::from(*byte) << (16 - 8 * index)
        });
        for index in 0..4 {
            if index <= chunk.len() {
                let sextet = (group >> (18 - 6 * index)) & 0x3f;
                encoded.push(char::from(ALPHABET[sextet as usize]));
            } else {
                encoded.push('=');
            }
        }
    }
    encoded
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_base64_matches_the_standard_vectors() {
        let cases = [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ];
        for (text, expected) in cases {
            assert_eq!(base64(text.as_bytes()), expected, "{text}");
        }
        assert_eq!(base64(&[0xff, 0xfe, 0xfd]), "//79");
    }

    #[test]
    fn test_osc52_wraps_the_text() {
        assert_eq!(osc52("é"), "\x1b]52;c;w6k=\x07");
        let mut out = Vec::new();
        write_osc52(&mut out, "foo").unwrap();
        assert_eq!(out, b"\x1b]52;c;Zm9v\x07");
    }

    #[test]
    fn test_mouse_sequences() {
        let mut out = Vec::new();
        set_mouse(&mut out, true).unwrap();
        set_mouse(&mut out, false).unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "\x1b[?1000h\x1b[?1006h\x1b[?1006l\x1b[?1000l"
        );
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn test_clipboard_programs_follow_the_display() {
        let names = |variables: &[&str]| -> Vec<&str> {
            clipboard_programs(|name| variables.contains(&name))
                .into_iter()
                .map(|(program, _)| program)
                .collect()
        };
        assert!(names(&[]).is_empty(), "no display: OSC 52 only");
        assert_eq!(names(&["WAYLAND_DISPLAY"]), ["wl-copy"]);
        assert_eq!(
            names(&["WAYLAND_DISPLAY", "DISPLAY"]),
            ["wl-copy", "xclip", "xsel"]
        );
        assert_eq!(opener(), "xdg-open");
    }

    #[cfg(unix)]
    #[test]
    fn test_pipe_to_reports_missing_and_failing_programs() {
        pipe_to("cat", &[], "text").unwrap();
        let missing = pipe_to("exlibrust-no-such-program", &[], "x").unwrap_err();
        assert_eq!(missing.kind(), io::ErrorKind::NotFound);
        assert!(pipe_to("false", &[], "x").is_err());
    }
}
