param([Parameter(Mandatory)] [string] $Setup)

$ErrorActionPreference = 'Stop'
$folder = "$env:LOCALAPPDATA\Programs\Glint"
$exe = "$folder\glint.exe"
$shortcut = "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\Glint.lnk"
$entry = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\KirDemorgan.Glint'

if (Test-Path $folder) { throw "Glint is already installed in $folder; run this on a clean machine" }

function Assert($condition, $message) {
    if (-not $condition) {
        Get-Content "$env:LOCALAPPDATA\Glint\glint.log" -ErrorAction SilentlyContinue
        throw $message
    }
    Write-Host "ok: $message"
}

function Invoke-Setup($path, $arguments) {
    $options = @{ FilePath = $path; PassThru = $true }
    if ($arguments) { $options.ArgumentList = $arguments }
    $process = Start-Process @options
    $null = $process.Handle
    Assert $process.WaitForExit(60000) "$(Split-Path $path -Leaf) $arguments finishes"
    Assert ($process.ExitCode -eq 0) "and reports success"
}

function Get-Glint { Get-Process glint -ErrorAction SilentlyContinue | Where-Object Path -eq $exe }

Invoke-Setup (Resolve-Path $Setup).Path
Assert (Test-Path $exe) 'the program is in place'
Assert (Test-Path $shortcut) 'the Start menu has a shortcut'
Assert (Test-Path $entry) 'Windows lists it among installed apps'
Start-Sleep -Seconds 10
Assert (Get-Glint) 'the installed Glint keeps running'

# Package managers download setup under a name of their own.
$renamed = Join-Path $env:TEMP 'package-manager-download.exe'
Copy-Item $Setup $renamed
$before = (Get-Glint).Id
Invoke-Setup $renamed '--install --silent'
Start-Sleep -Seconds 10
Assert ((Get-Glint) -and (Get-Glint).Id -ne $before) 'setup replaces a running Glint'

$quiet = (Get-ItemProperty $entry).QuietUninstallString
Assert ($quiet -eq "`"$exe`" --uninstall --silent") 'the installed apps entry knows how to uninstall silently'
Invoke-Setup $exe '--uninstall --silent'
for ($i = 0; $i -lt 30 -and (Test-Path $folder); $i++) { Start-Sleep -Seconds 1 }
Assert (-not (Get-Glint)) 'Glint has quit'
Assert (-not (Test-Path $folder)) 'the program folder is gone'
Assert (-not (Test-Path $shortcut)) 'the shortcut is gone'
Assert (-not (Test-Path $entry)) 'the installed apps entry is gone'
