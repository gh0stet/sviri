# Collects a finished `flutter build windows --release` and everything it needs into one folder,
# and signs it if that is set up.
param(
    [Parameter(Mandatory)] [string] $Out,
    # What the libmpv workflow has made.
    [Parameter(Mandatory)] [string] $Libmpv
)
$ErrorActionPreference = 'Stop'

New-Item -ItemType Directory $Out | Out-Null
Copy-Item -Recurse "$PSScriptRoot/../app/build/windows/x64/runner/Release/*" $Out
Copy-Item -Recurse "$Libmpv/*" $Out
# A fresh Windows does not have the C++ runtime.
$vs = & "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe" -latest -property installationPath
$runtime = Get-ChildItem "$vs\VC\Redist\MSVC\*\x64\Microsoft.VC*.CRT" | Select-Object -Last 1
Copy-Item "$runtime\msvcp140.dll", "$runtime\vcruntime140.dll", "$runtime\vcruntime140_1.dll" $Out
$programs = Get-ChildItem -Recurse $Out -Include *.exe, *.dll
& "$PSScriptRoot/sign.ps1" $programs.FullName
Get-ChildItem $Out
