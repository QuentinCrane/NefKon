#Requires -Version 7.2
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Workspace,
    [Parameter(Mandatory)][string]$RuntimeDirectory,
    [string]$Bin='nefkon-local-render',
    [string]$LabExe=(Join-Path $PSScriptRoot 'nefkon-lab.exe'),
    [string]$PreferencePath=(Join-Path $env:LOCALAPPDATA 'NefKon\preferences.toml'),
    [switch]$ReplaceConfig,[switch]$DebugBuild
)
$ErrorActionPreference='Stop'
if($Bin -notmatch '^[A-Za-z0-9_-]+$'){throw 'Invalid adapter bin name'}
$src=(Resolve-Path -LiteralPath $Workspace).Path
$runtime=(Resolve-Path -LiteralPath $RuntimeDirectory).Path
$lab=(Resolve-Path -LiteralPath $LabExe).Path
$manifest=Join-Path $src 'Cargo.toml'
if(!(Test-Path -LiteralPath $manifest -PathType Leaf)){throw 'Choose your authorized adapter Cargo workspace, not just SDK binaries.'}
$config=Join-Path (Split-Path $PreferencePath -Parent) 'external-renderer.toml'
if(Test-Path -LiteralPath $config){if(!$ReplaceConfig){throw 'Existing provider configuration; explicitly use -ReplaceConfig to replace it.'}}
$cargo=(Get-Command cargo -CommandType Application -ErrorAction Stop).Source
$meta=& $cargo metadata --offline --locked --no-deps --manifest-path $manifest --format-version 1
if($LASTEXITCODE){throw 'Local Cargo workspace metadata failed'}
$m=$meta|ConvertFrom-Json
if(!($m.packages.targets|Where-Object {$_.name -eq $Bin -and $_.kind -contains 'bin'})){throw 'Workspace does not declare the requested compatible adapter target.'}
$build=New-Item -ItemType Directory (Join-Path ([IO.Path]::GetTempPath()) ('NefKon-local-provider-build-'+[guid]::NewGuid().ToString('N')))
$profile=if($DebugBuild){'debug'}else{'release'}
Write-Host 'Building only your chosen local authorized adapter. No SDK files will be copied or downloaded.'
$created=$false;$registered=$false;$target=$null;$hash=$null
try{
    $args=@('build','--offline','--locked','--manifest-path',$manifest,'--bin',$Bin,'--target-dir',$build.FullName)
    if(!$DebugBuild){$args+='--release'}
    & $cargo @args
    if($LASTEXITCODE){throw 'Local adapter build failed'}
    $exe=Join-Path $build.FullName "$profile\$Bin.exe"
    if(!(Test-Path -LiteralPath $exe -PathType Leaf)){throw 'Cargo did not produce the declared executable'}
    $hash=(Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash.ToLowerInvariant()
    $target=Join-Path $runtime ("NefKon-local-provider-"+$hash.Substring(0,16)+'.exe')
    if(Test-Path -LiteralPath $target){
        if((Get-FileHash -LiteralPath $target -Algorithm SHA256).Hash.ToLowerInvariant() -ne $hash){throw 'Existing adapter file differs'}
    }else{[IO.File]::Copy($exe,$target,$false);$created=$true}
    & $lab provider-register $target $PreferencePath
    if($LASTEXITCODE){throw 'Adapter or runtime was not accepted; existing SDK files were not modified. Inspect the worker and verify your authorization.'}
    $registered=$true
    Write-Host "Ready: $target; restart NefKon."
} finally {
    if($created -and !$registered -and $target -and (Test-Path -LiteralPath $target)){
        if((Get-FileHash -LiteralPath $target).Hash.ToLowerInvariant() -eq $hash){Remove-Item -LiteralPath $target}
    }
    $actual=(Resolve-Path -LiteralPath $build.FullName).Path
    $temp=[IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\')+'\'
    if($actual.StartsWith($temp,[StringComparison]::OrdinalIgnoreCase) -and (Split-Path $actual -Leaf) -match '^NefKon-local-provider-build-[0-9a-f]{32}$'){
        Remove-Item -LiteralPath $actual -Recurse
    }
}
