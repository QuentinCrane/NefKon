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
    $paths=@('Cargo.toml','Cargo.lock','crates','apps/desktop','assets/icons','packaging/windows/VERSION','packaging/windows/nefkon.ico','scripts/z30_denoise.py','scripts/ai_ort_backend.py')
    git diff --quiet HEAD -- $paths
    if($LASTEXITCODE){throw 'Commit all build inputs before building a corresponding-source release candidate'}
    $untracked=@(git ls-files --others --exclude-standard -- $paths)
    if($LASTEXITCODE -or $untracked.Count){throw 'Untracked build inputs must be committed or excluded first'}
    $revision=(git rev-parse HEAD).Trim()
    $records=@(git ls-files -- $paths | Sort-Object | ForEach-Object {
        $file=Join-Path $repo $_
        $blob=(git rev-parse "${revision}:$_").Trim()
        $actual=(git hash-object --no-filters $file).Trim()
        if($LASTEXITCODE -or $actual-ne$blob){throw "Build input bytes differ from the Git blob (check line endings): $_"}
        [pscustomobject]@{name=$_;git_blob=$blob;sha256=(Get-FileHash -LiteralPath $file).Hash;bytes=(Get-Item -LiteralPath $file).Length}
    })
    cargo build --release --offline --locked --bin nefkon --bin nefkon-lab
    if($LASTEXITCODE){throw 'SDK-free Windows build failed'}
    if((git rev-parse HEAD).Trim()-ne$revision){throw 'Git revision changed while building'}
    foreach($record in $records){
        if((Get-FileHash -LiteralPath (Join-Path $repo $record.name)).Hash-ne$record.sha256){throw "Build input changed: $($record.name)"}
    }
    $release=Join-Path $env:CARGO_TARGET_DIR 'release'
    [pscustomobject]@{schema=1;revision=$revision;inputs=$records;app_sha256=(Get-FileHash (Join-Path $release 'nefkon.exe')).Hash;lab_sha256=(Get-FileHash (Join-Path $release 'nefkon-lab.exe')).Hash;rustc=(& rustc --version);cargo=(& cargo --version)}|ConvertTo-Json -Depth 5|Set-Content -LiteralPath (Join-Path $release 'build-provenance.json') -Encoding utf8
    Write-Host "Recorded exact build-input and binary hashes for $revision"
}finally{Pop-Location}
