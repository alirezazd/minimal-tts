# Vendor espeak-ng 1.51 for Windows: vendor\libespeak-ng.dll plus
# vendor\espeak-ng-data. 1.51 is the version the Ubuntu 24.04 AppImage build
# vendors, so both platforms phonemize identically (tests/corpus.*.txt hold
# CI to that). An administrative install unpacks the MSI without installing
# anything. Used by build-windows.ps1 and by CI.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$vendor = Join-Path $root vendor

if (Test-Path (Join-Path $vendor libespeak-ng.dll)) {
    Write-Host 'already present: vendor\libespeak-ng.dll'
    return
}
$work = Join-Path ([IO.Path]::GetTempPath()) "mtts-espeak-$([guid]::NewGuid())"
try {
    $msi = Join-Path $work 'espeak-ng-X64.msi'
    $x = Join-Path $work 'espeak'
    New-Item -ItemType Directory -Force $work, $x | Out-Null
    curl.exe -L -f --retry 3 -o $msi https://github.com/espeak-ng/espeak-ng/releases/download/1.51/espeak-ng-X64.msi
    if ($LASTEXITCODE) { throw 'espeak-ng download failed' }
    $p = Start-Process msiexec -ArgumentList "/a `"$msi`" /qn TARGETDIR=`"$x`"" -Wait -PassThru
    if ($p.ExitCode) { throw "msiexec /a failed ($($p.ExitCode))" }
    New-Item -ItemType Directory -Force $vendor | Out-Null
    Copy-Item "$x\eSpeak NG\libespeak-ng.dll" $vendor
    Copy-Item -Recurse "$x\eSpeak NG\espeak-ng-data" $vendor
    Write-Host 'vendored espeak-ng 1.51'
}
finally {
    if (Test-Path $work) { Remove-Item -Recurse -Force $work }
}
