#Requires -Version 7.2
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$PackageRoot,
    [Parameter(Mandatory)][string]$Evidence,
    [Parameter(Mandatory)][string]$RawPath,
    [Parameter(Mandatory)][string]$TargetIcc,
    [Parameter(Mandatory)][string]$AdapterExe
)
$ErrorActionPreference='Stop'
[Console]::OutputEncoding=[Text.UTF8Encoding]::new()
$package=(Resolve-Path -LiteralPath $PackageRoot).Path
$source=(Resolve-Path -LiteralPath $RawPath).Path
$adapter=(Resolve-Path -LiteralPath $AdapterExe).Path
$icc=(Resolve-Path -LiteralPath $TargetIcc).Path
$out=(New-Item -ItemType Directory -Force -Path $Evidence).FullName
$run=(New-Item -ItemType Directory (Join-Path ([IO.Path]::GetTempPath()) ('NefKon-edition-system-'+[guid]::NewGuid().ToString('N')))).FullName
$raw=Join-Path $run (Split-Path $source -Leaf);Copy-Item -LiteralPath $source -Destination $raw
$sourceSha=(Get-FileHash -LiteralPath $raw).Hash
$log=Join-Path $out 'system.log'
function Record($x){$x | Tee-Object -FilePath $log -Append}
function Check-Binary([string]$path){
    $bytes=[IO.File]::ReadAllBytes($path)
    $ascii=[Text.Encoding]::ASCII.GetString($bytes)
    $unicode=[Text.Encoding]::Unicode.GetString($bytes)
    $odd=[Text.Encoding]::Unicode.GetString($bytes,1,$bytes.Length-1)
    foreach($needle in @('NkImgSDK.dll','NkMiniLib.lib','prm.bin','Elm.nlf','RCSigProc.dll','nkfl_sys',$env:USERPROFILE,(Split-Path (Split-Path $PSScriptRoot -Parent) -Parent),([IO.Path]::GetTempPath().TrimEnd('\')))){
        if($ascii.IndexOf($needle,[StringComparison]::OrdinalIgnoreCase)-ge0 -or $unicode.IndexOf($needle,[StringComparison]::OrdinalIgnoreCase)-ge0 -or $odd.IndexOf($needle,[StringComparison]::OrdinalIgnoreCase)-ge0){throw "Restricted or private binary string: $needle in $path"}
    }
}
function Test-Payload([string]$root,[string]$edition,[bool]$installed){
    $expected=@('nefkon.exe','nefkon-lab.exe','LOCAL_PROVIDER.md','Build-Local-Provider.ps1','ThirdPartyNotices.txt','RELEASE-READINESS.md','checksums.json',"edition-$edition.txt")
    if($edition-eq'private'){$expected+='nefkon-private-provider.toml'}
    if($installed){$expected+='Uninstall.exe'}
    $actual=@(Get-ChildItem -LiteralPath $root -Recurse -File | ForEach-Object {[IO.Path]::GetRelativePath($root,$_.FullName)})
    if(Compare-Object ($expected|Sort-Object) ($actual|Sort-Object)){throw "Unexpected $edition payload: $($actual -join ', ')"}
    $rows=Get-Content -LiteralPath (Join-Path $root 'checksums.json') -Raw | ConvertFrom-Json
    if($rows.Count -ne ($expected.Count-1-[int]$installed)){throw 'Missing checksum entries'}
    $seen=@{}
    foreach($r in $rows){
        if($seen[$r.name] -or $r.name -notin $expected){throw 'Unexpected checksum entry'}
        $seen[$r.name]=$true
        $f=Get-Item -LiteralPath (Join-Path $root $r.name)
        if($f.Length-ne $r.bytes -or (Get-FileHash -LiteralPath $f.FullName).Hash -ne $r.sha256){throw "Payload digest mismatch: $($r.name)"}
    }
    if($edition-eq'public'){
        foreach($name in 'nefkon.exe','nefkon-lab.exe'){Check-Binary (Join-Path $root $name)}
        foreach($name in 'LOCAL_PROVIDER.md','Build-Local-Provider.ps1','ThirdPartyNotices.txt','RELEASE-READINESS.md','checksums.json'){
            $text=Get-Content -LiteralPath (Join-Path $root $name) -Raw
            if($text -match [regex]::Escape($env:USERPROFILE) -or $text -match [regex]::Escape((Split-Path (Split-Path $PSScriptRoot -Parent) -Parent)) -or $text -match [regex]::Escape([IO.Path]::GetTempPath().TrimEnd('\'))){throw "Private path in $name"}
        }
    }
    Record "PASS $edition payload ($($expected.Count) files; installed=$installed) allowlist, SHA256 and privacy checks"
}
function Snapshot-Registry{
    $state=@{}
    foreach($edition in 'public','private'){
        $key="HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\NefKon-$edition"
        $state[$edition]=if(Test-Path $key){(Get-ItemProperty -LiteralPath $key | ConvertTo-Json -Compress)}else{'absent'}
        $shortcut=Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs\NefKon-$edition.lnk"
        $state["$edition-shortcut"]=if(Test-Path -LiteralPath $shortcut){(Get-FileHash -LiteralPath $shortcut).Hash}else{'absent'}
    }
    return $state | ConvertTo-Json -Compress
}
function Run-App([string]$root,[string]$settings,[string]$name){
    $capture=Join-Path $out "$name.png";$trace=Join-Path $out "$name-startup.txt"
    $env:NEFKON_STARTUP_TRACE=$trace
    $proc=Start-Process -FilePath (Join-Path $root 'nefkon.exe') -ArgumentList ('--view=single --ui=reference --capture-exit --capture-ui "'+$capture+'" --settings-dir "'+$settings+'" "'+$raw+'"') -WindowStyle Hidden -PassThru
    if(!$proc.WaitForExit(90000)){Stop-Process -Id $proc.Id;throw "$name app launch timed out"}
    if($proc.ExitCode-ne0 -or !(Test-Path -LiteralPath $capture)){throw "$name screenshot failed $($proc.ExitCode)"}
    Remove-Item Env:NEFKON_STARTUP_TRACE -ErrorAction SilentlyContinue
    Record "PASS $name installed app started, rendered and captured"
}
$prev=Snapshot-Registry
$oldEnv=$env:NEFKON_EXTERNAL_RENDERER
Remove-Item Env:NEFKON_EXTERNAL_RENDERER -ErrorAction SilentlyContinue
$installedRoots=@{}
try{
    foreach($edition in 'public','private'){
        $dir=Join-Path $package $edition
        $zip=@(Get-ChildItem -LiteralPath $dir -File -Filter '*-portable.zip');$setup=@(Get-ChildItem -LiteralPath $dir -File -Filter '*-setup.exe')
        if($zip.Count-ne1 -or $setup.Count-ne1){throw "Missing edition files $edition"}
        $extract=Join-Path $run "zip-$edition";Expand-Archive -LiteralPath $zip[0].FullName -DestinationPath $extract
        Test-Payload $extract $edition $false
        $root=Join-Path ([IO.Path]::GetTempPath()) ('NefKon-edition-test-'+$edition+'-'+[guid]::NewGuid().ToString('N'))
        $installedRoots[$edition]=$root
        $process=Start-Process -FilePath $setup[0].FullName -ArgumentList ('/S /ISOLATED /D='+$root) -WindowStyle Hidden -PassThru
        if(!$process.WaitForExit(120000)){Stop-Process -Id $process.Id;throw 'Isolated installer timed out'}
        if($process.ExitCode-ne0){throw "Installer failure $edition exit $($process.ExitCode)"}
        Test-Payload $root $edition $true
        foreach($name in 'nefkon.exe','nefkon-lab.exe'){if((Get-FileHash "$extract\$name").Hash-ne(Get-FileHash "$root\$name").Hash){throw 'ZIP and installer binary differ'}}
    }
    foreach($name in 'nefkon.exe','nefkon-lab.exe'){
        if((Get-FileHash (Join-Path $installedRoots.public $name)).Hash-ne(Get-FileHash (Join-Path $installedRoots.private $name)).Hash){throw 'Edition binaries differ'}
    }
    Record 'PASS public and private editions use byte-identical executable files'
    if((Snapshot-Registry)-ne$prev){throw 'Isolated installer modified user registration'}
    $pub=$installedRoots.public;$priv=$installedRoots.private
    $r= & "$pub\nefkon-lab.exe" engines
    if($LASTEXITCODE -or $r -notmatch 'alternate=None'){throw 'Public edition unexpectedly configured SDK'}
    Record "PASS public clean startup: $r"
    Run-App $pub (Join-Path $run 'public-settings') 'public-first'
    $tif=Join-Path $run 'independent.tif'
    $r=& "$pub\nefkon-lab.exe" render-with auto $raw 0 $tif
    if($LASTEXITCODE -or $r -notmatch 'engine=rust' -or !(Test-Path $tif)){throw 'Public independent full render failed'}
    Record "PASS public full independent: $r"
    $r=& "$priv\nefkon-lab.exe" provider-check "$priv\nefkon-private-provider.toml"
    if($LASTEXITCODE -or $r -notmatch 'Ready'){throw 'Private manifest invalid'}
    Record "PASS private preconfiguration: $r"
    Run-App $priv (Join-Path $run 'private-settings') 'private-first'
    $native=Join-Path $run 'native.tif'
    & "$priv\nefkon-lab.exe" provider-render "$priv\nefkon-private-provider.toml" $raw $native $icc
    if($LASTEXITCODE -or !(Test-Path $native)){throw 'Private full RGB16 render failed'}
    Record 'PASS private full native RGB16 render'
    $settings=Join-Path $run 'public-registered'
    $pref=Join-Path $settings 'preferences.toml'
    & "$pub\nefkon-lab.exe" provider-register $adapter $pref
    if($LASTEXITCODE){throw 'Public explicit local register failed'}
    $config=Join-Path $settings 'external-renderer.toml'
    & "$pub\nefkon-lab.exe" provider-check $config
    if($LASTEXITCODE){throw 'Public saved provider check failed'}
    Run-App $pub $settings 'public-registered'
    $tampered=Join-Path $run 'tampered.toml'
    $data=Get-Content -LiteralPath $config -Raw
    $rx=[regex]::new('adapter_sha256 = "[0-9a-fA-F]{64}"')
    $bad=$rx.Replace($data,'adapter_sha256 = "'+('0'*64)+'"',1)
    if($bad-eq$data){throw 'Could not construct isolated tampered config'}
    $bad|Set-Content -LiteralPath $tampered -Encoding utf8
    & "$pub\nefkon-lab.exe" provider-check $tampered 2> (Join-Path $out 'tampered-config.log')
    if($LASTEXITCODE-eq0){throw 'Altered adapter fingerprint accepted'}
    Record 'PASS explicit user provider registration, persistence and tamper refusal'
    if($sourceSha-ne(Get-FileHash -LiteralPath $raw).Hash -or $sourceSha-ne(Get-FileHash -LiteralPath $source).Hash){throw 'RAW changed'}
    [pscustomobject]@{raw_sha256=$sourceSha;independent_sha256=(Get-FileHash $tif).Hash;native_sha256=(Get-FileHash $native).Hash;native_bytes=(Get-Item $native).Length;private_manifest_sha256=(Get-FileHash "$priv\nefkon-private-provider.toml").Hash}|ConvertTo-Json|Set-Content -LiteralPath (Join-Path $out 'render-checksums.json') -Encoding utf8
    foreach($edition in 'public','private'){
        $root=$installedRoots[$edition];$un=Join-Path $root 'Uninstall.exe'
        $proc=Start-Process -FilePath $un -ArgumentList '/S /ISOLATED' -WindowStyle Hidden -PassThru
        if(!$proc.WaitForExit(120000)){Stop-Process -Id $proc.Id;throw 'Isolated uninstaller timed out'}
        $deadline=(Get-Date).AddSeconds(20)
        do{if(!(Test-Path -LiteralPath $root)){break};Start-Sleep -Milliseconds 200}while((Get-Date)-lt$deadline)
        if(Test-Path -LiteralPath $root){throw "Isolated $edition uninstaller left files"}
        Record "PASS actual $edition uninstallation, no installed files remain"
    }
    if((Snapshot-Registry)-ne$prev){throw 'User registry/shortcuts changed'}
    Record 'ALL_EDITION_SYSTEM_TESTS_PASS'
}finally{
    if($null-ne$oldEnv){$env:NEFKON_EXTERNAL_RENDERER=$oldEnv}else{Remove-Item Env:NEFKON_EXTERNAL_RENDERER -ErrorAction SilentlyContinue}
    Remove-Item Env:NEFKON_STARTUP_TRACE -ErrorAction SilentlyContinue
    # Test dirs are never the installed user's app. Keep on failure for diagnosis.
    $run|Set-Content -LiteralPath (Join-Path $out 'trial-path.txt') -Encoding utf8
}

exit 0
