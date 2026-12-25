# Installs an old version that updates itself to the new one, the way it happens to users, and
# then uninstalls. Changes the current user's installed copy, so run it on a test machine only.
param(
    # Folder with an installer that has app/tool/old_version.dart, signed with any certificate.
    [Parameter(Mandatory)] [string] $Old,
    # Folder with the new installer and its notice, for http://127.0.0.1:8123/.
    [Parameter(Mandatory)] [string] $New
)
$ErrorActionPreference = 'Stop'

$oldSetup = (Get-Item "$Old\Music-Setup-*.exe").FullName
$newSetup = (Get-Item "$New\Music-Setup-*.exe").FullName
$newVersion = (Get-Item $newSetup).BaseName -replace '.*-'
$site = (Get-Item $New).FullName

$program = "$env:LOCALAPPDATA\Programs\Music"
$data = "$env:LOCALAPPDATA\Music App"
$shortcut = "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\Music.lnk"
$key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\{E3B9B3C5-6C0D-4E0E-9B1D-6A7F2C54D8A1}_is1'

$classes = 'HKCU:\Software\Classes'
$fileType = 'Gh0stet.Music.Audio'
function OffersToOpen([string] $extension) {
    $types = Get-Item "$classes\$extension\OpenWithProgids" -ErrorAction SilentlyContinue
    [bool] ($types -and $types.GetValueNames() -contains $fileType)
}

function Assert([bool] $ok, [string] $what) {
    if (-not $ok) {
        Get-ChildItem "$env:TEMP\Setup Log*.txt" | ForEach-Object { "== $_"; Get-Content $_ -Tail 60 } | Out-Host
        throw "Failed: $what"
    }
    Write-Host "ok: $what"
}
function Run([string] $file, [string[]] $arguments) {
    $process = Start-Process $file $arguments -PassThru
    $null = $process.Handle # Keeps the exit code readable.
    if (-not $process.WaitForExit(120000)) { throw "$file does not end" }
    $process.ExitCode
}
function WaitFor([scriptblock] $condition) {
    for ($i = 0; $i -lt 120; $i++) {
        if (& $condition) { return $true }
        Start-Sleep 1
    }
    $false
}

if (Test-Path $data) { Remove-Item -Recurse $data }
New-Item -ItemType Directory $data | Out-Null
[IO.File]::WriteAllText("$data\settings.json", '{"volume":42.0,"shuffle":true,"repeat":"all"}')
$settings = (Get-FileHash "$data\settings.json").Hash

Assert ((Run $oldSetup '/VERYSILENT', '/SUPPRESSMSGBOXES') -eq 0) 'installs'
Assert ((Get-ItemProperty $key).DisplayVersion -eq '0.0.1') 'Windows lists the old version'
Assert (Test-Path $shortcut) 'is in the start menu'
# Smart App Control blocks the app because of a single file without a signature.
$programs = @(Get-Item $oldSetup) + (Get-ChildItem -Recurse $program -Include *.exe, *.dll)
$unsigned = $programs | Where-Object { -not (Get-AuthenticodeSignature $_).SignerCertificate }
Assert ($programs.Name -contains 'unins000.exe') 'has an uninstaller'
Assert (-not $unsigned) "all $($programs.Count) programs are signed, except: $($unsigned.Name)"

$server = Start-Process python '-m', 'http.server', '8123', '--bind', '127.0.0.1', '-d', "`"$site`"" -PassThru
try {
    # Python can take a while to start on a new machine, and the app asks only once.
    Assert (WaitFor {
        try { [bool] (Invoke-WebRequest 'http://127.0.0.1:8123/windows-x64.json' -TimeoutSec 5) } catch { $false }
    }) 'the test server answers'
    $oldApp = Start-Process "$program\music_app.exe" -PassThru
    $updated = WaitFor {
        (Get-ItemProperty $key).DisplayVersion -eq $newVersion -and
            (Get-Process music_app -ErrorAction SilentlyContinue | Where-Object MainWindowTitle -eq 'Music')
    }
    if (Test-Path "$data\update-error.txt") { Get-Content "$data\update-error.txt" | Out-Host }
    Assert $updated 'the old version updates itself, and the new one opens'
} finally {
    Stop-Process $server
}
Assert $oldApp.HasExited 'the old version has closed'
$newApp = Get-Process music_app
Assert ($newApp.Path -eq "$program\music_app.exe") 'the installed copy runs'
Assert ($newApp.MainModule.FileVersionInfo.ProductVersion -like "$newVersion*") 'its version is the new one'
Assert ((Get-FileHash "$data\settings.json").Hash -eq $settings) 'the settings are the same'
Assert ([bool] (Get-ChildItem -Recurse -File "$data\library" | Where-Object {
    $copy = New-TemporaryFile
    Copy-Item $_ $copy -Force
    [Text.Encoding]::Latin1.GetString([IO.File]::ReadAllBytes($copy)).Contains('Survives updates')
})) 'the playlist is still there'

Assert ((Run $newSetup '/VERYSILENT', '/SUPPRESSMSGBOXES') -ne 0) 'does not install while the app is open'
Assert ((Run "$program\unins000.exe" '/VERYSILENT', '/SUPPRESSMSGBOXES') -ne 0) 'does not uninstall either'
Assert (-not $newApp.HasExited) 'the app is still open'
$newApp.CloseMainWindow() | Out-Null
Assert $newApp.WaitForExit(10000) 'the app closes'

Assert ((Run $oldSetup '/VERYSILENT', '/SUPPRESSMSGBOXES') -ne 0) 'an old installer does not replace a newer version'
Assert ((Run $newSetup '/VERYSILENT', '/SUPPRESSMSGBOXES') -eq 0) 'installs over itself'

Assert ((OffersToOpen '.mp3') -and (OffersToOpen '.flac')) 'is offered under "Open with"'
Assert ((Get-Item "$classes\$fileType\shell\open\command").GetValue('') -eq "`"$program\music_app.exe`" `"%1`"") 'and Windows knows how to start it'
Assert (-not (Get-Item "$classes\.mp3").GetValue('')) 'but it has not made itself the default player'

# Like the ones that Windows makes when it asks about network access.
New-NetFirewallRule -DisplayName 'Music test' -Direction Inbound -Program "$program\music_app.exe" | Out-Null
# As if the user had turned on "Start with Windows".
$run = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
# Some computers do not have this key until a program needs it.
if (-not (Test-Path $run)) { New-Item $run | Out-Null }
Set-ItemProperty $run Music "`"$program\music_app.exe`" --tray"
Assert ((Run "$program\unins000.exe" '/VERYSILENT', '/SUPPRESSMSGBOXES') -eq 0) 'uninstalls'
Assert (-not (Get-Item $run).GetValue('Music')) 'Windows no longer starts it'
Assert (-not (Get-NetFirewallRule -DisplayName 'Music test' -ErrorAction SilentlyContinue)) 'the firewall rule is gone'
# The uninstaller deletes itself a moment after it ends.
Assert (WaitFor { -not (Test-Path $program) }) 'the program folder is gone'
Assert (-not (Test-Path $shortcut)) 'the start menu entry is gone'
Assert (-not (Test-Path $key)) 'Windows does not list it any more'
Assert (-not (OffersToOpen '.mp3') -and -not (Test-Path "$classes\$fileType")) 'is no longer offered under "Open with"'
Assert (Test-Path "$data\library") 'the library is kept'
