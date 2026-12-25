# Signs programs for Windows, so that SmartScreen and Smart App Control let them run. Does nothing
# unless SIGN_COMMAND is set. That is PowerShell which signs the file in $args[0], for example
#   signtool sign /fd sha256 /tr http://timestamp.example.com /td sha256 /n "Name" $args[0]
param([Parameter(Mandatory, ValueFromRemainingArguments)] [string[]] $Files)
$ErrorActionPreference = 'Stop'

if (-not $env:SIGN_COMMAND) {
    Write-Host 'Not signed, because there is no SIGN_COMMAND'
    exit 0
}
$sign = [scriptblock]::Create($env:SIGN_COMMAND)
foreach ($file in $Files) {
    # Microsoft's runtime already is.
    if ((Get-AuthenticodeSignature $file).Status -eq 'Valid') { continue }
    $global:LASTEXITCODE = 0
    & $sign $file | Out-Host
    if ($LASTEXITCODE -ne 0) { throw "Could not sign $file" }
    # Windows trusts no certificate that a test has made up.
    if (-not $env:SIGN_TEST) {
        $status = (Get-AuthenticodeSignature $file).Status
        if ($status -ne 'Valid') { throw "The signature of $file is not valid: $status" }
    }
    Write-Host "Signed $file"
}
