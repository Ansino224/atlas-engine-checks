//! A hidden run shows nothing: while the example runs with `--hidden` none of its windows is
//! visible (except winit's zero-size event helper), the process does not own the focus, it exits 0
//! and reports a clean GPU validation. Windows only: PowerShell lists the windows of the process.
//! The listing is a PowerShell script (`Add-Type` with `DllImport`); no Rust `unsafe` is involved.
//! A positive control runs the same listing and the same check on a process whose window is
//! visible to Windows but not to a person (fully transparent, off screen, never activated), so a
//! listing or a check that saw nothing would fail it (L-ci-15). That window stays until the listing
//! has seen it (or a deadline, which fails the test): a fixed life ended between two samples on a
//! loaded machine (L-ci-54).

#![cfg(windows)]
#![allow(clippy::expect_used, reason = "a failing step of a test should panic")]

use std::os::windows::process::CommandExt;
use std::process::Command;

const EXE: &str = env!("CARGO_BIN_EXE_example-spinning-cube");
const CREATE_NO_WINDOW: u32 = 0x0800_0000; // fixed: the Windows process creation flag
/// The class of the helper window every winit program owns: zero size, transparent, not a window
/// a person can see.
const HELPER: &str = "Winit Thread Event Target";

const SCRIPT: &str = r#"
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type @"
using System; using System.Text; using System.Runtime.InteropServices;
public class W {
  public delegate bool P(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] public static extern bool EnumWindows(P p, IntPtr l);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
}
"@
# Warm up UI Automation before the start: its first FocusedElement call can take seconds on a
# loaded machine, long enough for a short run to end between two samples (seen 2026-11-29).
try { $null = [System.Windows.Automation.AutomationElement]::FocusedElement } catch {}
$out = [System.IO.Path]::GetTempFileName()
$p = Start-Process -FilePath '@EXE@' -ArgumentList @ARGS@ -PassThru -NoNewWindow -RedirectStandardOutput $out
$null = $p.Handle  # keeps the handle so ExitCode can be read
$seen = @{}; $samples = 0; $focus = 0; $stop = (Get-Date).AddSeconds(60)
$cb = [W+P]{ param($h, $l)
  $owner = 0; [void][W]::GetWindowThreadProcessId($h, [ref]$owner)
  if ($owner -eq $p.Id) {
    $c = New-Object System.Text.StringBuilder 256; [void][W]::GetClassName($h, $c, 256)
    $t = New-Object System.Text.StringBuilder 256; [void][W]::GetWindowText($h, $t, 256)
    $seen["$c|$t|$([W]::IsWindowVisible($h))"] = 1
  }
  return $true }
while (-not $p.HasExited) {
  if ((Get-Date) -gt $stop) { $p.Kill(); break }
  [void][W]::EnumWindows($cb, [IntPtr]::Zero)
  if ('@TELL@' -and -not (Test-Path '@TELL@') -and ($seen.Keys -like '*|@WANTED@|True')) {
    $null = New-Item -ItemType File '@TELL@'
  }
  try { if ([System.Windows.Automation.AutomationElement]::FocusedElement.Current.ProcessId -eq $p.Id) { $focus++ } } catch {}
  $samples++
  Start-Sleep -Milliseconds 10
}
$p.WaitForExit()
"samples=$samples focus=$focus exit=$($p.ExitCode)"
"windows=$($seen.Keys -join ';')"
'---'
Get-Content $out
Remove-Item $out
"#;

/// The control: a window Windows counts as visible (`IsWindowVisible`) that no person sees. It is
/// fully transparent, one pixel, far off screen, out of the taskbar, and never activated
/// (`ShowWithoutActivation`, `WS_EX_NOACTIVATE`), so the test does not take the owner's focus.
const CONTROL: &str = r#"
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms
Add-Type -ReferencedAssemblies System.Windows.Forms,System.Drawing -TypeDefinition @"
using System.Windows.Forms;
public class Quiet : Form {
  protected override bool ShowWithoutActivation { get { return true; } }
  protected override CreateParams CreateParams { get {
    CreateParams p = base.CreateParams; p.ExStyle |= 0x08000080; return p; } }
}
"@
$f = New-Object Quiet
$f.Text = '@TITLE@'
$f.FormBorderStyle = 'None'
$f.ShowInTaskbar = $false
$f.StartPosition = 'Manual'
$f.Opacity = 0
$f.Location = New-Object System.Drawing.Point(-32000, -32000)
$f.Size = New-Object System.Drawing.Size(1, 1)
$f.Show()
$stop = (Get-Date).AddSeconds(40)  # below the 60 s the listing waits
$told = $false
while (-not $told -and (Get-Date) -lt $stop) {
  [System.Windows.Forms.Application]::DoEvents(); Start-Sleep -Milliseconds 10
  $told = Test-Path '@TELL@'
}
$f.Close()
if (-not $told) { exit 3 }
"#;
/// The title of the control's window.
const CONTROL_TITLE: &str = "Atlas: visible control";

/// Runs the listing script on `exe` started with `args` (a PowerShell array literal); the first
/// two lines are `samples=N focus=N exit=N` and `windows=<class|title|visible;...>`, the
/// program's own output follows a `---` line. With `tell` (a window title and a file) the listing
/// makes the file once it has listed that window as visible.
fn run_listed(exe: &str, args: &str, tell: Option<(&str, &str)>) -> (String, bool) {
    let (title, file) = tell.unwrap_or_default();
    let script = SCRIPT
        .replace("@EXE@", exe)
        .replace("@ARGS@", args)
        .replace("@WANTED@", title)
        .replace("@TELL@", file);
    let output = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .expect("powershell starts");
    (
        String::from_utf8_lossy(&output.stdout).into_owned(),
        output.status.success(),
    )
}

/// The example with `--hidden`; 300 frames keep the run alive for about a second, so the listing
/// samples it more than once.
fn run_hidden(frames: u32) -> (String, bool) {
    run_listed(EXE, &format!("'--hidden','--frames','{frames}'"), None)
}

fn field<'a>(line: &'a str, name: &str) -> &'a str {
    line.split_whitespace()
        .find_map(|part| part.strip_prefix(&format!("{name}=")))
        .unwrap_or("")
}

/// The head line and the window list of a listing, after checking it sampled the process.
fn head_and_windows(text: &str) -> (&str, &str) {
    let mut lines = text.lines();
    let head = lines.next().unwrap_or("");
    let windows = lines.next().unwrap_or("").trim_start_matches("windows=");
    let samples: u32 = field(head, "samples").parse().unwrap_or(0);
    assert!(samples >= 1, "the process ended before one sample: {text}");
    (head, windows)
}

/// The check: the listed windows a person could see (every visible one but winit's helper).
fn visible_windows(windows: &str) -> Vec<&str> {
    windows
        .split(';')
        .filter(|w| w.ends_with("|True") && !w.starts_with(HELPER))
        .collect()
}

#[test]
fn hidden_example_has_no_visible_main_window_while_running() {
    let (text, ok) = run_hidden(300);
    assert!(ok, "powershell failed: {text}");
    let (head, windows) = head_and_windows(&text);
    // The window exists (the listing sees it) and is not visible.
    assert!(
        windows.contains("|Atlas: spinning cube|False"),
        "the window was not listed as hidden: {text}"
    );
    assert_eq!(visible_windows(windows), Vec::<&str>::new(), "{text}");
    assert_eq!(field(head, "focus"), "0", "the process took focus: {text}");
    assert_eq!(field(head, "exit"), "0", "the example failed: {text}");
}

#[test]
fn hidden_run_reports_the_same_gpu_validation_result() {
    let (text, ok) = run_hidden(300);
    assert!(ok, "powershell failed: {text}");
    let report = text.split("---").nth(1).unwrap_or("");
    assert!(report.contains("adapter:"), "{text}");
    assert!(report.contains("GPU validation clean"), "{text}");
    let presented: u32 = report
        .lines()
        .find(|l| l.contains("frames presented"))
        .and_then(|l| l.split_whitespace().next())
        .and_then(|n| n.parse().ok())
        .unwrap_or(0);
    assert!(presented >= 30, "frames drawn: {presented}: {text}");
}

#[test]
fn the_check_sees_a_window_windows_counts_as_visible() {
    let script = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("hidden-control-{}.ps1", std::process::id()));
    let told = script.with_extension("seen");
    let _ = std::fs::remove_file(&told);
    let file = told.display().to_string();
    let text = CONTROL.replace("@TITLE@", CONTROL_TITLE);
    std::fs::write(&script, text.replace("@TELL@", &file)).expect("write the control");
    let args = format!(
        "'-NoProfile','-NonInteractive','-ExecutionPolicy','Bypass','-File','\"{}\"'",
        script.display()
    );
    let (text, ok) = run_listed("powershell", &args, Some((CONTROL_TITLE, &file)));
    let _ = std::fs::remove_file(&script);
    let _ = std::fs::remove_file(&told);
    assert!(ok, "powershell failed: {text}");
    let (head, windows) = head_and_windows(&text);
    assert_eq!(field(head, "exit"), "0", "the control failed: {text}");
    let seen = visible_windows(windows);
    assert!(
        seen.iter()
            .any(|w| w.contains(&format!("|{CONTROL_TITLE}|"))),
        "the check missed the visible control window: {text}"
    );
}
