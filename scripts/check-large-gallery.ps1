[CmdletBinding()]
param([string]$ExePath=(Join-Path $PSScriptRoot '..\target\release\nefkon.exe'))
$ErrorActionPreference='Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type -AssemblyName System.Drawing
. (Join-Path $PSScriptRoot 'reference-ui-helpers.ps1')
$exe=(Resolve-Path -LiteralPath $ExePath).Path
$run=New-Item -ItemType Directory -Path (Join-Path ([IO.Path]::GetTempPath()) ('NefKon-gallery-'+[guid]::NewGuid().ToString('N')))
$photos=New-Item -ItemType Directory -Path (Join-Path $run '千张 JPEG')
$settings=Join-Path $run 'settings'
$log=Join-Path $run 'results.txt'
$bmp=[Drawing.Bitmap]::new(600,400)
$g=[Drawing.Graphics]::FromImage($bmp)
try{
 foreach($i in 1..1000){
  $g.Clear([Drawing.Color]::FromArgb(70,($i -shr 8),($i % 256)))
  $bmp.Save((Join-Path $photos ("frame-{0:D4}.jpg" -f $i)),[Drawing.Imaging.ImageFormat]::Jpeg)
 }
}finally{$g.Dispose();$bmp.Dispose()}
try{
 $timer=[Diagnostics.Stopwatch]::StartNew()
 $script:proc=Start-Process -FilePath $exe -ArgumentList ('--view=grid --ui=classic --settings-dir "'+$settings+'" "'+$photos+'"') -WindowStyle Hidden -PassThru
 Wait-ForControl '1000 项 / 1000 个文件'
 $ready=$timer.ElapsedMilliseconds
 Invoke-Control '筛选与排序'
 Wait-ForControl '搜索文件名'
 $entry=@(Get-Controls | Where-Object {$_.Current.Name -eq '搜索文件名' -and $_.Current.ControlType.ProgrammaticName -eq 'ControlType.Edit'})[0]
 $timer.Restart()
 $entry.GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern).SetValue('frame-1000')
 Wait-ForControl '1 项 / 1000 个文件'
 Wait-ForControl '照片 frame-1000.jpg'
 $search=$timer.ElapsedMilliseconds
 Invoke-Control '关闭筛选菜单'
 Invoke-Control '清除筛选'
 Wait-ForControl '1000 项 / 1000 个文件'
 Start-Sleep -Seconds 10
 $proc.Refresh()
 if($proc.HasExited){throw 'Unexpected exit'}
 Write-Result ("PASS 1000 synthetic JPEG entries after {0} ms, last name filtered in {1} ms and cleared, process peak after 10 s {2:N1} MiB" -f $ready,$search,($proc.PeakWorkingSet64/1MB))
}finally{Close-Trial;Write-Host "Test directory: $run"}
