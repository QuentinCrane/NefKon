[CmdletBinding()]
param(
 [string]$ExePath=(Join-Path $PSScriptRoot '..\..\target\release\nefkon.exe'),
 [string]$NefDirectory,
 [switch]$RepeatSamples,
 [ValidateRange(1000,50000)][int]$EntryCount=1000,
 [switch]$GpuMemory
)
$ErrorActionPreference='Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type -AssemblyName System.Drawing
. (Join-Path $PSScriptRoot 'reference-ui-helpers.ps1')
$exe=(Resolve-Path -LiteralPath $ExePath).Path
$run=New-Item -ItemType Directory -Path (Join-Path ([IO.Path]::GetTempPath()) ('NefKon-gallery-'+[guid]::NewGuid().ToString('N')))
$photos=New-Item -ItemType Directory -Path (Join-Path $run 'photos')
if($GpuMemory){. (Join-Path $PSScriptRoot 'measure-gpu.ps1')}
$sampler=$null
$script:proc=$null
$settings=Join-Path $run 'settings'
$log=Join-Path $run 'results.txt'
$digits=$EntryCount.ToString().Length
$stem="frame-{0:D$digits}"
$lastStem=$stem -f $EntryCount
if($NefDirectory -or $RepeatSamples){
 if(!$NefDirectory){$NefDirectory=Join-Path $PSScriptRoot '..\..\samples'}
 $sources=@(Get-ChildItem -LiteralPath $NefDirectory -File -Filter '*.nef' |
    Sort-Object Name | Select-Object -First $EntryCount)
 if(!$sources.Count){throw 'No NEF samples'}
 if(!$RepeatSamples -and $sources.Count -lt $EntryCount){throw "Need $EntryCount different NEF files. Use -RepeatSamples only for a repeated-entry test."}
 $bytes=($sources|Measure-Object Length -Sum).Sum
 if($run.PSDrive.Free -lt ($bytes+2GB)){throw 'Not enough free space for isolated NEF copies'}
 $seen=@{}
 $copies=@()
 foreach($source in $sources){
  $hash=(Get-FileHash -LiteralPath $source.FullName -Algorithm SHA256).Hash
  if($seen.ContainsKey($hash)){
   if(!$RepeatSamples){throw 'Duplicate NEF in independent test set'}
   continue
  }
  $target=Join-Path $photos ("${stem}.NEF" -f ($copies.Count+1))
  Copy-Item -LiteralPath $source.FullName -Destination $target
  if((Get-FileHash -LiteralPath $target).Hash -ne $hash){throw 'Bad NEF copy'}
  $seen[$hash]=$true
  $copies+=[pscustomobject]@{path=$target;hash=$hash}
 }
 # Hard links never point to a source file. Stay below the per-file NTFS link limit.
 $anchors=@($copies | ForEach-Object {$_.path})
 for($i=$copies.Count;$i -lt $EntryCount;$i++){
  $target=Join-Path $photos ("${stem}.NEF" -f ($i+1))
  $slot=$i%$copies.Count
  if(($i-$slot)%($copies.Count*1000) -eq 0){
   Copy-Item -LiteralPath $copies[$slot].path -Destination $target
   $anchors[$slot]=$target
  }else{
   $null=New-Item -ItemType HardLink -Path $target -Target $anchors[$slot]
  }
 }
 $dataset="NEF, $($copies.Count) unique files, $($EntryCount-$copies.Count) repeats"
 $lastName="$lastStem.NEF"
}else{
 $dataset='synthetic JPEG'
 $lastName="$lastStem.jpg"
 $bmp=[Drawing.Bitmap]::new(600,400)
 $g=[Drawing.Graphics]::FromImage($bmp)
 try{
  foreach($i in 1..$EntryCount){
   $g.Clear([Drawing.Color]::FromArgb(70,($i -shr 8),($i % 256)))
   $bmp.Save((Join-Path $photos ("${stem}.jpg" -f $i)),[Drawing.Imaging.ImageFormat]::Jpeg)
  }
 }finally{$g.Dispose();$bmp.Dispose()}
}
try{
 $timer=[Diagnostics.Stopwatch]::StartNew()
 $script:proc=Start-Process -FilePath $exe -ArgumentList ('--view=grid --ui=classic --settings-dir "'+$settings+'" "'+$photos+'"') -WindowStyle Hidden -PassThru
 if($GpuMemory){$sampler=Start-GpuSampler $proc}
 Wait-ForControl "$EntryCount 项 / $EntryCount 个文件"
 $ready=$timer.ElapsedMilliseconds
 Invoke-Control '筛选与排序'
 Wait-ForControl '搜索文件名'
 $entry=@(Get-Controls | Where-Object {$_.Current.Name -eq '搜索文件名' -and $_.Current.ControlType.ProgrammaticName -eq 'ControlType.Edit'})[0]
 $timer.Restart()
 $entry.GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern).SetValue($lastStem)
 $setValueMs=$timer.ElapsedMilliseconds
 Wait-ForControl "1 项 / $EntryCount 个文件"
 Wait-ForControl "照片 $lastName"
 $search=$timer.ElapsedMilliseconds
 Invoke-Control '关闭筛选菜单'
 Invoke-Control '清除筛选'
 Wait-ForControl "$EntryCount 项 / $EntryCount 个文件"
 Start-Sleep -Seconds 10
 $proc.Refresh()
 if($proc.HasExited){throw 'Unexpected exit'}
 $peak=$proc.PeakWorkingSet64
}finally{
 try{Close-Trial}finally{
  Write-Host "Test directory: $run"
  if($sampler){
   $gpu=Complete-GpuSampler $sampler (Join-Path $run 'gpu.csv')
   Write-Result ("GPU sampled across adapters, {0} readings. Max dedicated {1} MiB, shared {2} MiB, simultaneous total {3} MiB" -f $gpu.samples,$gpu.dedicatedMiB,$gpu.sharedMiB,$gpu.simultaneousMiB)
  }
 }
}
if($NefDirectory){
 if(@(Get-ChildItem -LiteralPath $photos -File -Filter '*.NEF').Count -ne $EntryCount){throw 'Unexpected NEF count after test'}
 foreach($copy in $copies){
  if((Get-FileHash -LiteralPath $copy.path).Hash -ne $copy.hash){throw 'Temporary RAW changed'}
 }
}
Write-Result ("PASS $EntryCount {0} entries after {1} ms, last name filtered in {2} ms (SetValue {3} ms) and cleared, peak working set through 10 s after reset {4:N1} MiB" -f $dataset,$ready,$search,$setValueMs,($peak/1MB))
