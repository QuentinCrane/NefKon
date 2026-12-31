#Requires -Version 7.2
param([Parameter(Mandatory)][string]$ExePath,[Parameter(Mandatory)][string]$LabPath,[Parameter(Mandatory)][string]$AdapterPath,[Parameter(Mandatory)][string]$RawPath,[Parameter(Mandatory)][string]$SecondRaw,[Parameter(Mandatory)][string]$EvidencePath)
$ErrorActionPreference='Stop';[Console]::OutputEncoding=[Text.UTF8Encoding]::new()
Add-Type -AssemblyName UIAutomationClient;Add-Type -AssemblyName UIAutomationTypes
. (Join-Path $PSScriptRoot 'reference-ui-helpers.ps1')
$exe=(Resolve-Path -LiteralPath $ExePath).Path;$lab=(Resolve-Path -LiteralPath $LabPath).Path;$adapter=(Resolve-Path -LiteralPath $AdapterPath).Path
$files=@('NkImgSDK.dll','Elm.dll','Elm.nlf','prm.bin','RCSigProc.dll','tbb.dll','tbbmalloc.dll')
$run=(New-Item -Type Directory (Join-Path ([IO.Path]::GetTempPath()) ('NefKon-native-runtime-ui-'+[guid]::NewGuid().ToString('N')))).FullName
$out=(New-Item -Type Directory -Force $EvidencePath).FullName;$run|Set-Content "$out/trial-path.txt";$log="$out/ui.log";$trace="$out/preview.tsv";$oldTrace=$env:NEFKON_PREVIEW_TRACE;$env:NEFKON_PREVIEW_TRACE=$trace
$settings=(New-Item -Type Directory "$run/settings").FullName;$runtime=(New-Item -Type Directory "$run/runtime").FullName;$base=Split-Path $adapter -Parent
$src=(Resolve-Path -LiteralPath $RawPath).Path;$src2=(Resolve-Path -LiteralPath $SecondRaw).Path
$raw=Join-Path $run (Split-Path $src -Leaf);$other=Join-Path $run (Split-Path $src2 -Leaf);Copy-Item -LiteralPath $src -Destination $raw;Copy-Item -LiteralPath $src2 -Destination $other
$sha=[ordered]@{};foreach($p in @($adapter)+@($files|ForEach-Object{Join-Path $base $_})){ $sha[$p]=(Get-FileHash -LiteralPath $p).Hash;Copy-Item -LiteralPath $p -Destination $runtime }
$sha[$src]=(Get-FileHash -LiteralPath $src).Hash;$sha[$src2]=(Get-FileHash -LiteralPath $src2).Hash
$trialAdapter=Join-Path $runtime (Split-Path $adapter -Leaf);$dep=Join-Path $runtime 'Elm.nlf';$initial=[IO.File]::ReadAllBytes($dep);$mtime=[IO.File]::GetLastWriteTimeUtc($dep)
function Frame([string]$name,[string]$provider){
 $limit=(Get-Date).AddSeconds(40)
 do {
  if($proc.HasExited){throw 'trial app exited'}
  if(Test-Path -LiteralPath $trace){
   $rows=@(Get-Content -LiteralPath $trace | Where-Object {$_ -like "$($proc.Id)`t*"});$request=@($rows|Where-Object {$_ -match '`trequest`t'.Replace('`t',"`t")})|Select-Object -Last 1
   if($request){$f=$request.Split("`t");if($f[3]-eq$name -and @($rows|Where-Object {$_ -like "$($proc.Id)`t$($f[1])`taccept`t$name`tReady*"}).Count){
      $label=@(Get-Controls|Where-Object {$_.Current.Name -like 'RAW 显影*'}|ForEach-Object Current|ForEach-Object Name)|Select-Object -First 1
      if($label -and $label -like $provider){Write-Result "PASS current source $name gen=$($f[1]): $label";return}
   }}
  }
  Start-Sleep -Milliseconds 200
 }while((Get-Date)-lt$limit)
 @(Get-Controls|ForEach-Object {$_.Current.Name})|Set-Content "$out/failure-controls.txt";throw "No accepted $name using $provider"
}
try {
 & $lab provider-register $trialAdapter (Join-Path $settings 'preferences.toml')
 if($LASTEXITCODE){throw 'private runtime registration failed'}
 $script:proc=Start-Process -FilePath $exe -ArgumentList ('--view=single --ui=studio --settings-dir "'+$settings+'" "'+$raw+'"') -WindowStyle Hidden -PassThru
 Wait-ForControl 'RAW 显影*';Frame (Split-Path $raw -Leaf) '*local RGB16 worker*'
 Invoke-Control "照片 $(Split-Path $other -Leaf)";Frame (Split-Path $other -Leaf) '*local RGB16 worker*'
 $mutated=[byte[]]$initial.Clone();$mutated[0]=$mutated[0] -bxor 1;[IO.File]::WriteAllBytes($dep,$mutated);[IO.File]::SetLastWriteTimeUtc($dep,$mtime)
 if((Get-Item -LiteralPath $dep).Length-ne$initial.Length){throw 'wrong mutation length'}
 Invoke-Control "照片 $(Split-Path $raw -Leaf)";Frame (Split-Path $raw -Leaf) '*rust*'
 Write-Result 'PASS a previously rendered native photo cannot use stale ready frames after runtime tamper'
 [IO.File]::WriteAllBytes($dep,$initial);[IO.File]::SetLastWriteTimeUtc($dep,$mtime)
 Invoke-Control "照片 $(Split-Path $other -Leaf)";Frame (Split-Path $other -Leaf) '*local RGB16 worker*'
 Invoke-Control "照片 $(Split-Path $raw -Leaf)";Frame (Split-Path $raw -Leaf) '*local RGB16 worker*'
 foreach($p in $sha.Keys){if((Get-FileHash -LiteralPath $p).Hash-ne$sha[$p]){throw "Original changed $p"}}
 if((Get-FileHash -LiteralPath $raw).Hash-ne$sha[$src] -or (Get-FileHash -LiteralPath $other).Hash-ne$sha[$src2]){throw 'copy changed'}
 Write-Result 'ALL_NATIVE_UI_RUNTIME_GUARD_PASS'
}finally{try{Close-Trial}catch{if($script:proc -and !$script:proc.HasExited){Stop-Process -Id $script:proc.Id}};$env:NEFKON_PREVIEW_TRACE=$oldTrace;Write-Host "Evidence: $run"}
