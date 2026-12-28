# Starts the program, fails if it closes by itself, and takes a picture of the screen.
param([string]$Program, [string]$Picture)
$ErrorActionPreference = "Stop"

$errors = Join-Path $env:TEMP "dygn-errors.txt"
$process = Start-Process -FilePath $Program -PassThru -RedirectStandardError $errors
Start-Sleep -Seconds 15

Add-Type -AssemblyName System.Drawing, System.Windows.Forms
$screen = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
$image = New-Object System.Drawing.Bitmap $screen.Width, $screen.Height
$graphics = [System.Drawing.Graphics]::FromImage($image)
$graphics.CopyFromScreen($screen.Location, [System.Drawing.Point]::Empty, $screen.Size)
$image.Save((Join-Path (Get-Location) $Picture))

if ($process.HasExited) {
    Get-Content $errors
    throw "The program closed with code $($process.ExitCode)"
}
$process.Refresh()
if ($process.MainWindowHandle -eq 0) { throw "The program has no window" }
Stop-Process -Id $process.Id
