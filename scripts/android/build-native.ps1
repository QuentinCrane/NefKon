param([string]$OutputDirectory = "$PSScriptRoot/../../apps/android/app/build/generated/jniLibs")
$ErrorActionPreference = 'Stop'
$bin = Join-Path $env:ANDROID_HOME 'ndk/28.2.13676358/toolchains/llvm/prebuilt/windows-x86_64/bin'
$env:CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER = "$bin/aarch64-linux-android30-clang.cmd"
$env:CARGO_TARGET_X86_64_LINUX_ANDROID_LINKER = "$bin/x86_64-linux-android30-clang.cmd"
$target = if ($env:NEFKON_ANDROID_CARGO_TARGET_DIR) { [IO.Path]::GetFullPath($env:NEFKON_ANDROID_CARGO_TARGET_DIR) } else { Join-Path $PSScriptRoot '../../target' }
$repo=(Resolve-Path "$PSScriptRoot/../..").Path
# Rust panic metadata can otherwise expose the build user's name or local
# registry/SDK paths even in a stripped JNI library. Match desktop practice.
$previousFlags=$env:CARGO_ENCODED_RUSTFLAGS
$flags=@()
foreach($pair in @(@([IO.Path]::GetTempPath().TrimEnd([char[]]@('/','\')),'/tmp/build'),@($env:USERPROFILE,'/home/build'),@($env:CARGO_HOME,'/cargo/build'),@($env:RUSTUP_HOME,'/rustup/build'),@($env:ANDROID_HOME,'/android/sdk'),@($env:GRADLE_USER_HOME,'/gradle/build'),@($repo,'/src/nefkon'))){
    $local=$pair[0];$mapped=$pair[1]
    if([string]::IsNullOrWhiteSpace($local)){continue}
    foreach($prefix in @($local,('\\?\'+$local),($local.Replace('\','/'))) | Select-Object -Unique){
        $flags+=@('--remap-path-prefix',"$prefix=$mapped")
    }
}
$env:CARGO_ENCODED_RUSTFLAGS=$flags -join [char]31
Push-Location $repo
try {
    cargo build --locked --release --target-dir $target -p nefkon-android --target aarch64-linux-android --target x86_64-linux-android
    if ($LASTEXITCODE) { throw 'Android native build failed' }
    $abis = @{'arm64-v8a'='aarch64-linux-android'; 'x86_64'='x86_64-linux-android'}
    foreach ($abi in $abis.Keys) {
        New-Item -ItemType Directory -Force "$OutputDirectory/$abi" | Out-Null
        Copy-Item -LiteralPath "$target/$($abis[$abi])/release/libnefkon_android.so" -Destination "$OutputDirectory/$abi/"
    }
} finally {
    Pop-Location
    $env:CARGO_ENCODED_RUSTFLAGS=$previousFlags
}
