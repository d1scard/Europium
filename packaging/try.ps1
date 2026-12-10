# Open a note with the program, and take a picture of the screen.
param([string]$exe)
$ErrorActionPreference = "Stop"
$exe = (Resolve-Path $exe).Path
$out = (Resolve-Path "target/windows").Path
$tmp = Join-Path $env:RUNNER_TEMP "try"
$notes = Join-Path $tmp "Notes"
New-Item -ItemType Directory -Force "$notes/.obsidian", "$tmp/config" | Out-Null
$party = [char]::ConvertFromUtf32(0x1F389)
Set-Content -Encoding utf8 "$notes/Hello.md" "# It works $party`n`nSome **bold** text, ``code``, math `$x^2`$ and a [[link]].`n`n- [x] Done`n"
$env:XDG_CONFIG_HOME = "$tmp/config"
$p = Start-Process $exe -ArgumentList "`"$notes\Hello.md`"" -PassThru -RedirectStandardError "$out/try.log"
Start-Sleep 20
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
$shot = New-Object System.Drawing.Bitmap $b.Width, $b.Height
[System.Drawing.Graphics]::FromImage($shot).CopyFromScreen($b.Location, [System.Drawing.Point]::Empty, $b.Size)
$shot.Save("$out/try.png")
$p.Refresh()
Get-Content "$out/try.log"
if ($p.HasExited) { throw "It stopped: $($p.ExitCode)" }
"Window: $($p.MainWindowTitle)"
if ($p.MainWindowTitle -ne "Notes - Europium") { throw "Not the window that was expected" }
Stop-Process $p
