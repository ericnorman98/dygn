# Starts the program and takes a picture of its window. Fails if the program closes by itself, has no
# window or draws nothing.
param([string]$Program, [string]$Picture)
$ErrorActionPreference = "Stop"

$errors = Join-Path $env:TEMP "dygn-errors.txt"
$process = Start-Process -FilePath $Program -PassThru -RedirectStandardError $errors
Start-Sleep -Seconds 15

if ($process.HasExited) {
    Get-Content $errors
    throw "The program closed with code $($process.ExitCode)"
}
$process.Refresh()
$window = $process.MainWindowHandle
if ($window -eq 0) { throw "The program has no window" }

# The picture is of what the window holds, not of the screen. A window that draws nothing is
# see-through, and the desktop behind it has more colours than the program.
Add-Type -AssemblyName System.Drawing
Add-Type -Namespace Win32 -Name User32 -MemberDefinition @'
[DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr window, int[] edges);
[DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr window, IntPtr target, uint flags);
'@
$edges = New-Object int[] 4 # left, top, right, bottom
if (-not [Win32.User32]::GetWindowRect($window, $edges)) { throw "The window has no size" }
$image = New-Object System.Drawing.Bitmap ($edges[2] - $edges[0]), ($edges[3] - $edges[1])
$graphics = [System.Drawing.Graphics]::FromImage($image)
$target = $graphics.GetHdc()
$renderFullContent = 2 # without it, nothing that is drawn with Direct3D comes along
$printed = [Win32.User32]::PrintWindow($window, $target, $renderFullContent)
$graphics.ReleaseHdc($target)
if (-not $printed) { throw "Windows gave no picture of the window" }
$image.Save((Join-Path (Get-Location) $Picture))
Stop-Process -Id $process.Id

# An empty window has fewer than 100 colours. The program's first page has about 2,200.
$colours = [int](magick identify -format %k $Picture)
if ($colours -lt 1000) { throw "The program drew nothing: the picture has only $colours colours" }
