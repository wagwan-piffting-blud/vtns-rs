# Build vtpaul for every shipping target and collect the results into dist/.
# The steps are shared by every engine and live in
# ttsbuild/build_targets.common.ps1 (a submodule), which explains each option.
#
#     pwsh -File build_targets.ps1
#     pwsh -File build_targets.ps1 -Only linux-arm64
#     pwsh -File build_targets.ps1 -NoMac
#     pwsh -File build_targets.ps1 -Dist /mnt/d/drop
#     pwsh -File build_targets.ps1 -Check
#     pwsh -File build_targets.ps1 -NoBuild -Check   check dist/ as it is
#
# -Only takes macos-universal, windows-amd64, windows-x86, linux-amd64,
# linux-x86, linux-arm64, linux-armv7 or linux-armv6.

param(
    [string]$Only = "",
    [string]$Dist = "dist",
    [string]$MacHost = "wags@192.168.1.86",
    [string]$MacPath = "",
    [switch]$NoMac,
    [switch]$Check,
    [switch]$NoBuild,
    [switch]$NoDist
)

$ErrorActionPreference = "Stop"
Set-Location $PSScriptRoot
# .NET calls ([System.IO.File] etc.) resolve relative paths against the
# process's directory, which Set-Location leaves where the shell started
[Environment]::CurrentDirectory = $PSScriptRoot
$Root = $PSScriptRoot

# ---- per-app -----------------------------------------------------------------

$Bin = "vtpaul"
$CrateDir = "."
$Select = @("--bin", "vtpaul")
if (-not $MacPath) { $MacPath = "/Users/wags/mnt/wags-desktop-documents/vtpaul/vtpaul-rs" }
# Reproducible, path-free binaries: rustc points std's panic locations at the
# local rust-src copy (under the home directory) and cargo passes this crate's
# absolute path for some sources, so map both to fixed names. /Brepro makes
# lld-link write a content hash instead of the link time.
# rustc takes the LAST mapping that matches, so the broad $HOME one goes first,
# or it would shadow the two inside it.
$sysroot = (& rustc --print sysroot).Trim()
$remap = @("--remap-path-prefix=$HOME=~",
           "--remap-path-prefix=$sysroot=/rustc-sysroot",
           "--remap-path-prefix=$((Resolve-Path $PSScriptRoot).Path)=vtpaul")
$Flags = @{ all = $remap; windows = @("-Clink-arg=/Brepro"); linux = @() }

function Invoke-AppPre { }

function Get-AppArtifact($x, [string]$p) { return $p }

# Every run renders each phrase (or only those listed in p). {in} and {out}
# are the phrase and output files; any other {key} is $CheckPaths[key], a
# local path that is converted for Wine and the Mac. Phrases are written as
# raw ASCII bytes. Each voice, every engine generation (the 2014 install, the
# 2009 ones and 2004 Paul), the 64-bit-DLL variant, prosody and the encoders.
$CheckPhrases = @(
    "The National Weather Service in Norman has issued a severe thunderstorm warning for Cleveland County until 5:45 PM CDT.",
    "On 10/07/2026 the total was `$1,234.56; call 1-800-555-0199 or write to wx@example.gov.",
    "Is this the right road? Yes -- turn left at the third light, then go 2.5 miles north.",
    "Hola a todos. El servicio meteorologico nacional ha emitido un aviso de tormenta severa."
)
$CheckPaths = @{
    data    = Join-Path $PSScriptRoot "../all_voices"
    paul09  = Join-Path $PSScriptRoot "../all_voices/old_paul_install/Paul"
    julie09 = Join-Path $PSScriptRoot "../all_voices/old_julie_violeta/Julie"
    viol09  = Join-Path $PSScriptRoot "../all_voices/old_julie_violeta/Violeta"
    paul04  = Join-Path $PSScriptRoot "../all_voices/2004_paul"
}
$CheckRuns = @(
    @{ k = "paul";    p = 0..2; a = @("--data", "{data}", "-o", "{out}", "-f", "{in}") },
    @{ k = "kate";    p = 0..2; a = @("--data", "{data}", "--voice", "kate", "-o", "{out}", "-f", "{in}") },
    @{ k = "julie";   p = 0..2; a = @("--data", "{data}", "--voice", "julie", "-o", "{out}", "-f", "{in}") },
    @{ k = "james";   p = 0..2; a = @("--data", "{data}", "--voice", "james", "-o", "{out}", "-f", "{in}") },
    @{ k = "violeta"; p = @(3); a = @("--data", "{data}", "--voice", "violeta", "-o", "{out}", "-f", "{in}") },
    @{ k = "paul-x64"; p = 0..2; a = @("--data", "{data}", "--x64", "-o", "{out}", "-f", "{in}") },
    @{ k = "paul-prosody"; p = @(0); a = @("--data", "{data}", "--rate", "150", "--pitch", "120", "--volume", "80", "-o", "{out}", "-f", "{in}") },
    @{ k = "paul-mulaw"; p = @(0); a = @("--data", "{data}", "--format", "mulaw-wav", "-o", "{out}", "-f", "{in}") },
    @{ k = "paul-adpcm"; p = @(0); a = @("--data", "{data}", "--format", "adpcm", "-o", "{out}", "-f", "{in}") },
    @{ k = "paul-2009";  p = 0..2; a = @("--data", "{paul09}", "-o", "{out}", "-f", "{in}") },
    @{ k = "julie-2009"; p = 0..2; a = @("--data", "{julie09}", "--voice", "julie", "-o", "{out}", "-f", "{in}") },
    @{ k = "violeta-2009"; p = @(3); a = @("--data", "{viol09}", "--voice", "violeta", "-o", "{out}", "-f", "{in}") },
    @{ k = "paul-2004";  p = 0..2; a = @("--data", "{paul04}", "-o", "{out}", "-f", "{in}") },
    @{ k = "paul-2004-prosody"; p = @(0); a = @("--data", "{paul04}", "--rate", "150", "--pitch", "120", "--volume", "80", "-o", "{out}", "-f", "{in}") }
)

# ---- end per-app -------------------------------------------------------------

. (Join-Path $PSScriptRoot "ttsbuild/build_targets.common.ps1")
