# Prepare a Windows shell to build Quant.
#
# The workspace patches `ring` to a git revision (for watchOS). Built from git,
# ring generates its assembly with Perl and assembles it with the NASM at
# `target/tools/windows/nasm/nasm.exe` inside its own checkout, and the vendored
# OpenSSL runs Perl too. This script finds a native Perl and NASM, copies NASM
# where ring looks, and points both build scripts at the native Perl (Git
# Bash's MSYS Perl cannot run OpenSSL's Configure).
#
#   winget install StrawberryPerl.StrawberryPerl NASM.NASM
#   . scripts\windows-build-tools.ps1      # dot-source to keep the variables
#
# In GitHub Actions the variables also go to GITHUB_ENV for later steps.

$ErrorActionPreference = 'Stop'

function Find-Tool([string] $Name, [string[]] $Candidates) {
	foreach ($candidate in $Candidates) {
		if ($candidate -and (Test-Path $candidate)) { return (Resolve-Path $candidate).Path }
	}
	$found = Get-Command $Name -ErrorAction SilentlyContinue |
		Where-Object { $_.Source -notmatch '\\Git\\usr\\bin\\' } |
		Select-Object -First 1
	if ($found) { return $found.Source }
	throw "$Name was not found. Install it with: winget install $(if ($Name -eq 'perl') { 'StrawberryPerl.StrawberryPerl' } else { 'NASM.NASM' })"
}

$perl = Find-Tool 'perl' @('C:\Strawberry\perl\bin\perl.exe')
$nasm = Find-Tool 'nasm' @(
	"$env:ProgramFiles\NASM\nasm.exe",
	"$env:LOCALAPPDATA\bin\NASM\nasm.exe"
)
Write-Host "perl: $perl"
Write-Host "nasm: $nasm"

$root = Split-Path -Parent $PSScriptRoot
Push-Location $root
try {
	cargo fetch --locked
	if ($LASTEXITCODE -ne 0) { throw 'cargo fetch failed' }
} finally {
	Pop-Location
}

$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $HOME '.cargo' }
$checkouts = Get-ChildItem (Join-Path $cargoHome 'git\checkouts') -Directory -Filter 'ring-*' -ErrorAction SilentlyContinue |
	Get-ChildItem -Directory
if (-not $checkouts) { throw "no ring checkout under $cargoHome\git\checkouts" }
foreach ($checkout in $checkouts) {
	$tools = Join-Path $checkout.FullName 'target\tools\windows\nasm'
	New-Item -ItemType Directory -Force -Path $tools | Out-Null
	Copy-Item $nasm (Join-Path $tools 'nasm.exe') -Force
	Write-Host "nasm copied into $($checkout.FullName)"
}

$env:PERL_EXECUTABLE = $perl
$env:OPENSSL_SRC_PERL = $perl
if ($env:GITHUB_ENV) {
	"PERL_EXECUTABLE=$perl" | Out-File -FilePath $env:GITHUB_ENV -Append -Encoding utf8
	"OPENSSL_SRC_PERL=$perl" | Out-File -FilePath $env:GITHUB_ENV -Append -Encoding utf8
}
