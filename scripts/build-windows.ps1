# Build the Quant window for Windows (Win32): `windows`, or `windows-preview`
# for the synthetic-data design preview. Needs Visual Studio's C++ build
# tools (the "Desktop development with C++" workload) and the leptoskit CLI
# built from the revision in Cargo.toml. Extra arguments go to
# `leptoskit build`, such as --release.
param(
    [Parameter(Mandatory = $true, Position = 0)]
    [ValidateSet('windows', 'windows-preview')]
    [string] $Target,
    [Parameter(ValueFromRemainingArguments = $true)]
    [string[]] $Rest
)
$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..')
$leptoskit = if ($env:LEPTOSKIT) { $env:LEPTOSKIT } else { 'leptoskit' }
& $leptoskit --app-target $Target build --platform windows @Rest
exit $LASTEXITCODE
