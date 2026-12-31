#Requires -Version 7.2
param([Parameter(Mandatory)][string]$PackageRoot,[Parameter(Mandatory)][string]$Evidence,[Parameter(Mandatory)][string]$RawPath,[Parameter(Mandatory)][string]$AdapterExe,[Parameter(Mandatory)][string]$TargetIcc,[Parameter(Mandatory)][string]$OldSetup)
$ErrorActionPreference='Stop'
$repo=(Resolve-Path (Join-Path $PSScriptRoot '../..')).Path
$out=(New-Item -ItemType Directory -Force $Evidence).FullName
$run=(New-Item -ItemType Directory (Join-Path ([IO.Path]::GetTempPath()) ('NefKon-r29-system-'+[guid]::NewGuid().ToString('N')))).FullName
$root=Join-Path ([IO.Path]::GetTempPath()) ('NefKon-edition-test-unified-'+[guid]::NewGuid().ToString('N'))
$settings=Join-Path $run 'settings';$pref=Join-Path $settings 'preferences.toml';$conf=Join-Path $settings 'external-renderer.toml'
$raw=Join-Path $run (Split-Path $RawPath -Leaf); Copy-Item -LiteralPath $RawPath -Destination $raw
$sha=(Get-FileHash -LiteralPath $raw).Hash
$setup=@(Get-ChildItem -LiteralPath $PackageRoot -Filter '*setup.exe');$zip=@(Get-ChildItem -LiteralPath $PackageRoot -Filter '*portable.zip')
if($setup.Count-ne1 -or $zip.Count-ne1){throw 'Expected exactly one setup and portable ZIP'}
$setup=$setup[0].FullName
function Log($msg){$msg|Tee-Object -FilePath (Join-Path $out 'system.log') -Append}
function Run([string]$exe,[string]$arguments,[int]$timeout=120000){
 $p=Start-Process -FilePath $exe -ArgumentList $arguments -WindowStyle Hidden -PassThru
 if(!$p.WaitForExit($timeout)){Stop-Process -Id $p.Id;throw "Process timed out: $exe"}
 if($p.ExitCode-ne0){throw "Exit $($p.ExitCode): $exe"}
}
function Install([string]$exe){Run $exe ('/S /ISOLATED /D='+$root)}
function CheckConfig {
 & "$root\nefkon-lab.exe" provider-check $conf
 if($LASTEXITCODE){throw 'SDK registration was not preserved'}
}
function RegistrySnapshot{
 $rows=foreach($suffix in '', '-public','-private','Preview'){
  $key='HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\NefKon'+$suffix
  if(Test-Path -LiteralPath $key){Get-ItemProperty -LiteralPath $key|ConvertTo-Json -Compress}else{'absent'}
 };$rows -join '|'
}
$reg=RegistrySnapshot
$previousRenderer=$env:NEFKON_EXTERNAL_RENDERER
Remove-Item Env:NEFKON_EXTERNAL_RENDERER -ErrorAction SilentlyContinue
try {
 $ex=Join-Path $run 'portable';Expand-Archive -LiteralPath $zip[0].FullName -DestinationPath $ex
 $files=@('nefkon.exe','nefkon-lab.exe','LOCAL_PROVIDER.md','Build-Local-Provider.ps1','ThirdPartyNotices.txt','RELEASE-READINESS.md','checksums.json','edition-unified.txt')
 if(Compare-Object ($files|Sort-Object) (@(Get-ChildItem -LiteralPath $ex -File).Name|Sort-Object)){throw 'Unexpected portable payload'}
 foreach($r in (Get-Content "$ex\checksums.json" -Raw|ConvertFrom-Json)){
  if($r.name -notin $files -or (Get-FileHash -LiteralPath "$ex\$($r.name)").Hash-ne$r.sha256){throw 'Payload hash mismatch'}
 }
 Log 'PASS single portable allowlist and hashes (no Nikon runtime/adapter)'
 Install $OldSetup
 # Existing r28 public installed in isolated target. Upgrade to new actual WPF executable.
 Install $setup
 foreach($f in 'nefkon.exe','nefkon-lab.exe'){if((Get-FileHash "$root\$f").Hash-ne(Get-FileHash "$ex\$f").Hash){throw 'Installed file differs'}}
 if(Test-Path "$root\edition-public.txt"){throw 'Legacy marker not replaced'}
 Log 'PASS r28c public -> unified WPF/NSIS install and exact binary payload'
 $lab="$root\nefkon-lab.exe"
 $result=& $lab engines
 if($LASTEXITCODE -or $result -notmatch 'alternate=None'){throw 'Unexpected provider'}
 $ind=Join-Path $run 'independent.tif'
 & $lab render-with auto $raw 0 $ind
 if($LASTEXITCODE -or !(Test-Path $ind)){throw 'Independent development failed'}
 Log 'PASS clean independent full RAW'
 $adapter=(Resolve-Path -LiteralPath $AdapterExe).Path
 & $lab provider-import $adapter $pref
 if($LASTEXITCODE){throw 'Explicit EXE import failed'}
 CheckConfig
 $configSha=(Get-FileHash $conf).Hash
 $old=(Get-Content -LiteralPath $conf -Raw)
 # Vendor installer-like filename must not get launched even if PE.
 Copy-Item -LiteralPath $adapter -Destination (Join-Path $run 'SDK-Setup.exe')
 & $lab provider-import (Join-Path $run 'SDK-Setup.exe') $pref 2> "$out\official-exe-reject.log"
 if($LASTEXITCODE-eq0 -or $configSha-ne(Get-FileHash $conf).Hash){throw 'Rejected installer changed selection'}
 Log 'PASS explicit compatible EXE and inert SDK installer-like file rejection'
 # Bundle created only from the user-authorised local runtime for this isolated test.
 $bundle=Join-Path $run 'bundle';New-Item -ItemType Directory $bundle|Out-Null
 $files=@([regex]::Matches($old,'(?m)^name = "([^"]+)"') | ForEach-Object {$_.Groups[1].Value})
 Copy-Item -LiteralPath $adapter -Destination $bundle
 foreach($name in $files){Copy-Item -LiteralPath (Join-Path (Split-Path $adapter -Parent) $name) -Destination $bundle}
 $archive=Join-Path $run 'adapter.zip'
 Compress-Archive -Path "$bundle\*" -DestinationPath $archive
 & $lab provider-import $archive $pref
 if($LASTEXITCODE){throw 'ZIP import failed'}
 CheckConfig
 $c=(Get-Content -LiteralPath $conf -Raw)
 if($c -notmatch 'local-provider'){throw 'ZIP not persisted under stable settings'}
 $configSha=(Get-FileHash $conf).Hash
 # Malicious paths/duplicate archives are tested without invoking an executable.
 Add-Type -AssemblyName System.IO.Compression.FileSystem
 $bad=Join-Path $run 'traversal.zip'
 $z=[IO.Compression.ZipFile]::Open($bad,[IO.Compression.ZipArchiveMode]::Create)
 try{$e=$z.CreateEntry('../escape.exe');$w=[IO.StreamWriter]::new($e.Open());$w.Write('not a PE');$w.Dispose()}finally{$z.Dispose()}
 & $lab provider-import $bad $pref 2> "$out\traversal-reject.log"
 if($LASTEXITCODE-eq0 -or $configSha-ne(Get-FileHash $conf).Hash -or (Test-Path (Join-Path $settings 'escape.exe'))){throw 'Traversal rejection failed'}
 # The input archive is no longer needed once the verified local bundle exists.
 Remove-Item -LiteralPath $archive
 CheckConfig
 Log 'PASS stable ZIP import, input archive deletion and traversal rejection preserving prior config'
 $native=Join-Path $run 'native.tif'
 & $lab provider-render $conf $raw $native $TargetIcc
 if($LASTEXITCODE -or !(Test-Path $native)){throw 'Native full render failed'}
 Log 'PASS native full RAW RGB16'
 foreach($n in 1,2){
  Install $setup
  if($configSha-ne(Get-FileHash $conf).Hash){throw "Upgrade $n modified selection"}
  CheckConfig
  Log "PASS actual upgrade $n retained exact provider"
 }
 $capture=Join-Path $out 'native-startup.png'
 Run "$root\nefkon.exe" ('--view=single --ui=reference --capture-exit --capture-ui "'+$capture+'" --settings-dir "'+$settings+'" "'+$raw+'"')
 if(!(Test-Path $capture)){throw 'Native app capture missing'}
 Log 'PASS restarted installed application with persistent provider'
 $badConf=Join-Path $run 'bad-config.toml'
 $c -replace '(?m)^adapter_sha256 = "[^"]+"',('adapter_sha256 = "'+('0'*64)+'"')|Set-Content -LiteralPath $badConf
 & $lab provider-check $badConf 2> "$out\tamper-reject.log"
 if($LASTEXITCODE-eq0){throw 'Altered adapter fingerprint accepted'}
 Log 'PASS invalid fingerprint refused'
 # Mutate only the temporary managed copy and restore exact original bytes.
 $managed=@(Get-ChildItem -LiteralPath "$settings\local-provider" -Recurse -File -Filter '*.dll')
 if(!$managed.Count){throw 'Missing managed runtime for guard test'}
 $testFile=$managed[0].FullName
 $original=[IO.File]::ReadAllBytes($testFile);$copy=[byte[]]$original.Clone()
 $copy[$copy.Length-1]=$copy[$copy.Length-1] -bxor 1
 [IO.File]::WriteAllBytes($testFile,$copy)
 try{
  & $lab provider-check $conf 2> "$out\runtime-tamper.log"
  if($LASTEXITCODE-eq0){throw 'Altered local runtime accepted'}
 }finally{[IO.File]::WriteAllBytes($testFile,$original)}
 CheckConfig
 Log 'PASS changed managed runtime refused and exact restoration re-enabled'
 Run "$root\Uninstall.exe" '/S /ISOLATED'
 Start-Sleep -Seconds 2
 if(Test-Path "$root\nefkon.exe"){throw 'Uninstall retained program'}
 if($configSha-ne(Get-FileHash $conf).Hash){throw 'Uninstall changed provider selection'}
 if((RegistrySnapshot)-ne$reg){throw 'Test modified real uninstall registration'}
 if($sha-ne(Get-FileHash $raw).Hash -or $sha-ne(Get-FileHash $RawPath).Hash){throw 'Original RAW changed'}
 [pscustomobject]@{raw_sha=$sha;native_sha=(Get-FileHash $native).Hash;independent_sha=(Get-FileHash $ind).Hash;config_sha=$configSha;setup_sha=(Get-FileHash $setup).Hash}|ConvertTo-Json|Set-Content "$out\checksums.json" -Encoding utf8
 Log 'PASS ordinary uninstall retained provider, user registry untouched, original RAW unchanged'
 Log 'ALL_UNIFIED_SYSTEM_PASS'
}finally{
 $run|Set-Content "$out\trial-path.txt" -Encoding utf8
 $root|Set-Content "$out\install-path.txt" -Encoding utf8
 if($null-ne$previousRenderer){$env:NEFKON_EXTERNAL_RENDERER=$previousRenderer}
}

