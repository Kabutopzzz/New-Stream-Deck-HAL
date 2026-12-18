//! The Co-pilot's voice: Windows' own offline speech, in a helper process that lives while the plugin does.

use std::io::Write as _;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Sender};

/// Speaks each line it reads, cutting off the one before. It ends when its input closes.
/// The text only ever arrives as data on stdin, never as part of a command.
#[cfg(windows)]
const SPEAKER: &str = "Add-Type -AssemblyName System.Speech; \
$v = New-Object System.Speech.Synthesis.SpeechSynthesizer; \
try { $v.SelectVoiceByHints('Male') } catch {}; \
$v.Rate = 0; $v.Volume = 85; \
while ($null -ne ($line = [Console]::In.ReadLine())) { \
$v.SpeakAsyncCancelAll(); [void]$v.SpeakAsync($line) }";

#[derive(Default)]
pub struct Voice {
    lines: Option<Sender<String>>,
}

impl Voice {
    /// Queues `text` to be spoken. Starts the helper on first use; never blocks the caller.
    pub fn say(&mut self, text: &str) {
        let line = one_line(text);
        if line.is_empty() {
            return;
        }
        let lines = self.lines.get_or_insert_with(start);
        if let Err(mpsc::SendError(line)) = lines.send(line) {
            // The helper went away; one fresh start, then the line is dropped.
            let fresh = start();
            let _ = fresh.send(line);
            self.lines = Some(fresh);
        }
    }
}

impl Voice {
    /// Falls silent at once: the helper ends when its input closes. The next line starts a new one.
    pub fn hush(&mut self) {
        self.lines = None;
    }
}

/// Render ticks it takes to say `text`, near enough to move the voice bars.
#[must_use]
pub fn ticks_to_say(text: &str) -> u64 {
    u64::try_from(text.chars().count()).unwrap_or(0) + 6
}

fn one_line(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .trim()
        .to_owned()
}

fn start() -> Sender<String> {
    let (sender, receiver) = mpsc::channel::<String>();
    std::thread::spawn(move || {
        let Some(mut child) = speaker() else {
            return;
        };
        if let Some(mut input) = child.stdin.take() {
            for line in receiver {
                if writeln!(input, "{line}")
                    .and_then(|()| input.flush())
                    .is_err()
                {
                    break;
                }
            }
        }
        // Its input is closed now, so it ends by itself.
        let _ = child.wait();
    });
    sender
}

#[cfg(windows)]
fn speaker() -> Option<Child> {
    use std::os::windows::process::CommandExt as _;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let root = std::env::var_os("SystemRoot")?;
    let shell = std::path::Path::new(&root).join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    Command::new(shell)
        .args(["-NoProfile", "-NonInteractive", "-Command", SPEAKER])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .ok()
}

#[cfg(not(windows))]
fn speaker() -> Option<Child> {
    let _ = (Command::new("true"), Stdio::null());
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_break_cannot_start_a_second_line() {
        assert_eq!(
            one_line(" Hull 20 percent.\r\nexit\u{7} "),
            "Hull 20 percent.  exit"
        );
        assert_eq!(one_line("\n"), "");
    }
}
