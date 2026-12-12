# Build the VTNS GUI for every shipping target and collect the installers into
# one folder.
#
#     pwsh -File build_targets.ps1
#     pwsh -File build_targets.ps1 -Only linux-arm64
#     pwsh -File build_targets.ps1 -Dist /mnt/d/drop
#     pwsh -File build_targets.ps1 -Arm64Host ""   # arm64 here: native on arm64, else qemu (slow)
#
# No voices ship with it: the app finds them in a folder the user picks,
# $VTPAUL_DATA, its own folder or the platform's default folders
# (src/install.rs).
#
# Unlike the CLI, the GUI cannot be cross-built: Tauri links each platform's
# own webview (WebView2, webkitgtk, WKWebView). So each target builds where
# that webview lives:
#
#   windows-amd64    a Windows host, cargo tauri build     NSIS setup .exe + .msi + portable .exe
#   windows-x86      a Windows host, cargo tauri build     NSIS setup .exe + .msi + portable .exe
#   linux-amd64      this host's Docker, linux/Dockerfile  .deb + .AppImage
#   linux-arm64      the Pi 5's Docker over ssh://         .deb + .AppImage
#   macos-universal  the Mac over ssh, build_macos.sh      signed, notarized .dmg
#
# The Windows targets are skipped anywhere but Windows (WiX, for the .msi,
# runs only there); CI builds them on a Windows runner (ttsbuild's
# engine.yml), as it builds each of the others on a runner of its own. The
# portable .exe is the app alone, VTNS_<version>_<arch>-portable.exe; it
# needs the WebView2 runtime that Windows 10/11 ship with.
#
# The Linux builds send only vtpaul-rs as context and bring the bundles back
# with --output, so nothing has to be synced to the Pi. The Mac sees this
# folder over NFS and writes its .dmg straight into gui/dist; it asks for the
# login keychain password (codesign needs it unlocked).

param(
    [string]$Only = "",
    [string]$Dist = "",
    [switch]$NoDist,
    [string]$Arm64Host = "wags@192.168.1.250",
    [string]$MacHost = "wags@192.168.1.86",
    [string]$MacGui = "/Users/wags/mnt/wags-desktop-documents/vtpaul/vtpaul-rs/gui"
)

$ErrorActionPreference = "Stop"
$gui = $PSScriptRoot
$root = Split-Path $gui -Parent
# the release version CI hands the build (ttsbuild/calver/SPEC.md)
. (Join-Path $root "ttsbuild/calver/gui.ps1")
$guiDist = Join-Path $gui "dist"
if (-not $Dist) { $Dist = $guiDist }
if (-not (Test-Path $Dist)) { New-Item -ItemType Directory -Path $Dist | Out-Null }
$distFull = (Resolve-Path $Dist).Path
$onArm64 = [System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture -eq "Arm64"

$targets = @(
    @{ n = "windows-amd64";   note = "Windows 10/11 x64 (WebView2)"; t = "x86_64-pc-windows-msvc"; arch = "x64"; sapi = "x64,x86" },
    @{ n = "windows-x86";     note = "Windows 10/11 32-bit (WebView2)"; t = "i686-pc-windows-msvc"; arch = "x86"; sapi = "x86" },
    @{ n = "linux-amd64";     note = "64-bit Linux PC, glibc 2.35+" },
    @{ n = "linux-arm64";     note = "Raspberry Pi 4/5, 64-bit OS, glibc 2.35+" },
    @{ n = "macos-universal"; note = "Apple silicon + Intel, macOS 11+" }
)

function Collect($files) {
    foreach ($f in $files) {
        $shown = $f.Name
        if ($NoDist) {
            $shown = $f.FullName
        } else {
            Copy-Item $f.FullName (Join-Path $distFull $f.Name) -Force
        }
        $script:built += [pscustomobject]@{
            Target = $script:cur; Name = $shown; MB = [math]::Round($f.Length / 1MB, 1)
        }
    }
}

function Build-Linux($arch, $dockerHost) {
    $tmp = Join-Path ([System.IO.Path]::GetTempPath()) "vtns-gui-$arch-$([guid]::NewGuid().ToString('N'))"
    $argv = @()
    if ($dockerHost) { $argv += @("-H", "ssh://$dockerHost") }
    $argv += @("build", "--platform", "linux/$arch")
    # CI's sccache-action exports these; the Dockerfile then compiles through sccache
    if ($env:ACTIONS_RUNTIME_TOKEN -and $env:ACTIONS_RESULTS_URL) {
        $argv += @("--secret", "id=gha_token,env=ACTIONS_RUNTIME_TOKEN", "--secret", "id=gha_url,env=ACTIONS_RESULTS_URL")
    }
    $argv += Get-DockerVersionArgs
    $argv += @("-f", (Join-Path $gui "linux/Dockerfile"),
               "--output", "type=local,dest=$tmp", $root)
    & docker @argv
    if ($LASTEXITCODE -ne 0) { throw "docker build for linux/$arch failed" }
    Collect (Get-ChildItem $tmp -File)
    # with -NoDist the bundles stay where they were built, the paths listed
    if (-not $NoDist) { Remove-Item $tmp -Recurse -Force }
}

# --target puts everything under target/<triple>/release, the installers in
# its bundle/ and the bare app beside them, copied out as the portable exe.
# The SAPI 5 engine DLLs (ttsbuild/ttsvoice/sapi) go first into
# target/ttsvoice-sapi, which tauri.windows.conf.json ships as sapi\ and
# registers from the installers: an x64 install serves 64- and 32-bit
# programs, an x86 one 32-bit programs.
function Build-Windows($x) {
    if (-not $IsWindows) {
        if ($Only) { throw "$($x.n) builds only on Windows; CI's Windows runner builds it" }
        Write-Host "  skipped: builds only on Windows; CI's Windows runner builds it" -ForegroundColor Yellow
        return
    }
    $rel = Join-Path $gui "target/$($x.t)/release"
    $bundle = Join-Path $rel "bundle"
    # stale installers of an older version must not be collected
    if (Test-Path $bundle) { Remove-Item $bundle -Recurse -Force }
    Push-Location $gui
    try {
        if ((& rustup target list --installed) -notcontains $x.t) {
            & rustup target add $x.t
            if ($LASTEXITCODE -ne 0) { throw "rustup target add $($x.t) failed" }
        }
        & (Join-Path $root "ttsbuild/ttsvoice/sapi/build.ps1") -Out (Join-Path $gui "target/ttsvoice-sapi") `
            -Helper "vtns-gui.exe" -Arch $x.sapi -TargetDir (Join-Path $gui "target/ttsvoice-sapi-build")
        $versionArgs = Get-TauriVersionArgs
        & cargo tauri build --target $x.t --bundles nsis,msi @versionArgs
        if ($LASTEXITCODE -ne 0) { throw "$($x.n) failed" }
    } finally {
        Pop-Location
    }
    $conf = Get-Content (Join-Path $gui "tauri.conf.json") -Raw | ConvertFrom-Json
    $portable = Join-Path $rel "$($conf.productName)_$($conf.version)_$($x.arch)-portable.exe"
    Copy-Item (Join-Path $rel "vtns-gui.exe") $portable -Force
    Reset-BundleType $portable
    $files = @(Get-ChildItem (Join-Path $bundle "nsis") -Filter "*.exe") +
             @(Get-ChildItem (Join-Path $bundle "msi") -Filter "*.msi") +
             @(Get-Item $portable)
    Collect $files
}

$built = @()
foreach ($x in $targets) {
    if ($Only -and $x.n -ne $Only) { continue }
    $cur = $x.n
    Write-Host ""
    Write-Host "=== $($x.n) " -NoNewline
    Write-Host "($($x.note))" -ForegroundColor DarkGray

    switch ($x.n) {
        { $_ -in "windows-amd64", "windows-x86" } {
            Build-Windows $x
        }
        "linux-amd64" {
            Build-Linux "amd64" ""
        }
        "linux-arm64" {
            if (-not $Arm64Host -and -not $onArm64) {
                Write-Host "  no -Arm64Host: building under qemu on this host's Docker, expect hours" -ForegroundColor Yellow
            }
            Build-Linux "arm64" $Arm64Host
        }
        "macos-universal" {
            & ssh -t $MacHost "security unlock-keychain ~/Library/Keychains/login.keychain-db && cd $MacGui && bash build_macos.sh"
            if ($LASTEXITCODE -ne 0) { throw "macos-universal failed" }
            # build_macos.sh writes it into gui/dist over NFS
            $dmg = Get-ChildItem $guiDist -Filter "VTNS_*_universal.dmg" |
                Sort-Object LastWriteTime | Select-Object -Last 1
            if ($guiDist -ne $distFull -and -not $NoDist) {
                Copy-Item $dmg.FullName (Join-Path $distFull $dmg.Name) -Force
            }
            $built += [pscustomobject]@{
                Target = $cur; Name = $dmg.Name; MB = [math]::Round($dmg.Length / 1MB, 1)
            }
        }
    }
}

Write-Host ""
$built | Format-Table Target, Name, MB -AutoSize
if (-not $NoDist) { Write-Host "collected into $distFull" -ForegroundColor Green }
