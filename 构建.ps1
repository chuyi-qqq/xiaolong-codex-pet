#requires -Version 7.0
param(
    [string]$Toolchain,
    [switch]$Offline
)
$ErrorActionPreference = 'Stop'
$root = $PSScriptRoot
$saved = @{}
foreach ($key in 'PATH','CARGO_TARGET_DIR','CARGO_ENCODED_RUSTFLAGS','CARGO_NET_OFFLINE','CODEX_HOME','TMP','TEMP','XL_RUST_LLD') {
    $saved[$key]=[Environment]::GetEnvironmentVariable($key,'Process')
}
function Invoke-CheckedCargo {
    & cargo.exe @args
    if ($LASTEXITCODE) { throw "cargo $($args[0]) failed ($LASTEXITCODE)" }
}
Push-Location -LiteralPath $root
try {
    $env:TMP = Join-Path $root '_drafts\temp'
    $env:TEMP = $env:TMP
    $env:CODEX_HOME = Join-Path $root '_drafts\mock-codex-home'
    foreach($dir in @($env:TMP,$env:CODEX_HOME)){ [IO.Directory]::CreateDirectory($dir) | Out-Null }
    if (!$env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR=Join-Path $root 'target' }
    if ($Offline) { $env:CARGO_NET_OFFLINE='true' }
    if ($Toolchain) {
        $Toolchain = (Resolve-Path -LiteralPath $Toolchain).Path
        $env:Path = (Join-Path $Toolchain 'bin')+';'+$env:Path
    }
    $sysroot = (& rustc.exe --print sysroot)
    if ($LASTEXITCODE) { throw '请先安装 Windows x64 Rust 工具链。' }
    $flags=@("--remap-path-prefix=$root=./","--remap-path-prefix=$sysroot=/rust")
    if($env:CARGO_HOME){ $flags+="--remap-path-prefix=$env:CARGO_HOME=/cargo" }
    if($env:USERPROFILE){ $flags+="--remap-path-prefix=$env:USERPROFILE=/user" }
    if ((& rustc.exe -vV) -contains 'host: x86_64-pc-windows-gnu') {
        $bin=Join-Path $sysroot 'lib\rustlib\x86_64-pc-windows-gnu\bin'
        $env:XL_RUST_LLD=Join-Path $bin 'rust-lld.exe'
        $env:Path=(Join-Path $bin 'self-contained')+';'+$env:Path
        $tool=Join-Path $env:TEMP 'import-lib.exe'
        & rustc.exe --edition 2021 -Clinker=rust-lld 'tools\dlltool.rs' -o $tool
        if($LASTEXITCODE){throw '构建导入库工具失败。'}
        $flags+=@('-Clinker=rust-lld',"-Cdlltool=$tool")
    }
    $env:CARGO_ENCODED_RUSTFLAGS=$flags -join [char]31
    Invoke-CheckedCargo fmt --all '--' --check
    Invoke-CheckedCargo check --locked --all-targets
    Invoke-CheckedCargo clippy --locked --all-targets '--' -D warnings
    Invoke-CheckedCargo test --locked --all-targets
    Invoke-CheckedCargo build --locked --release --bins
    Write-Output (Join-Path $env:CARGO_TARGET_DIR 'release')
} finally {
    Pop-Location
    foreach($key in $saved.Keys){
        if ($null -eq $saved[$key]) { [Environment]::SetEnvironmentVariable($key,$null,'Process') }
        else { [Environment]::SetEnvironmentVariable($key,$saved[$key],'Process') }
    }
}
