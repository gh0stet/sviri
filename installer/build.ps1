# Makes Music-Setup-<version>.exe from the folder that package.ps1 has made.
param(
    [Parameter(Mandatory)] [string] $Version,
    [Parameter(Mandatory)] [string] $Source,
    [Parameter(Mandatory)] [string] $Out
)
$ErrorActionPreference = 'Stop'

New-Item -ItemType Directory -Force $Out | Out-Null
$options = @('/Qp', "/DVersion=$Version", "/DSource=$(Resolve-Path $Source)", "/DOutput=$(Resolve-Path $Out)")
if ($env:SIGN_COMMAND) {
    # Inno Setup signs the uninstaller and the installer with it. $q is a quote, $f is the file.
    $options += '/DSigned', ('/Ssign=pwsh -NoProfile -File $q' + "$PSScriptRoot\sign.ps1" + '$q $f')
}
ISCC @options "$PSScriptRoot\music.iss"
if ($LASTEXITCODE -ne 0) { throw 'Inno Setup failed' }
