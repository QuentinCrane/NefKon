#Requires -Version 7.2
param([Parameter(Mandatory)][string]$TargetDirectory,[int]$Jobs=6)
$ErrorActionPreference='Stop'
$repo=Split-Path (Split-Path $PSScriptRoot -Parent) -Parent
$env:CARGO_TARGET_DIR=[IO.Path]::GetFullPath($TargetDirectory)
$env:CARGO_BUILD_JOBS=[string][math]::Clamp($Jobs,1,16)
$flags=@()
foreach($pair in @(@($repo,'/src/nefkon'),@($env:USERPROFILE,'/home/build'),@([IO.Path]::GetTempPath().TrimEnd('\'),'/tmp/build'))){
    $local=$pair[0];$mapped=$pair[1]
    foreach($prefix in @($local,('\\?\'+$local),($local.Replace('\','/'))) | Select-Object -Unique){
        $flags+=@('--remap-path-prefix',"$prefix=$mapped")
    }
}
$env:CARGO_ENCODED_RUSTFLAGS=$flags -join [char]31
Push-Location $repo
try{
    cargo build --release --offline --locked --bin nefkon --bin nefkon-lab
    if($LASTEXITCODE){throw 'SDK-free Windows build failed'}
}finally{Pop-Location}
