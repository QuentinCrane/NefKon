[CmdletBinding()]
param([string]$ExePath=(Join-Path $PSScriptRoot '..\..\target\release\nefkon.exe'))
$ErrorActionPreference='Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type -AssemblyName System.Drawing
. (Join-Path $PSScriptRoot 'reference-ui-helpers.ps1')
$exe=(Resolve-Path -LiteralPath $ExePath).Path
$run=New-Item -ItemType Directory -Path (Join-Path ([IO.Path]::GetTempPath()) ('NefKon-rgb-'+[guid]::NewGuid().ToString('N')))
$settings=Join-Path $run 'settings'
$log=Join-Path $run 'result.txt'
foreach($ext in 'jpg','tif'){
 $inputDir=New-Item -ItemType Directory (Join-Path $run $ext)
 $photo=Join-Path $inputDir "RGB.$ext"
 $test=[Drawing.Bitmap]::new(600,400)
 $g=[Drawing.Graphics]::FromImage($test)
 $g.Clear([Drawing.Color]::FromArgb(80,90,100))
 $format=if($ext -eq 'jpg'){[Drawing.Imaging.ImageFormat]::Jpeg}else{[Drawing.Imaging.ImageFormat]::Tiff}
 $test.Save($photo,$format)
 $g.Dispose();$test.Dispose()
 $hash=(Get-FileHash -LiteralPath $photo).Hash
 try{
  foreach($step in 'edit','restart'){
   $script:proc=Start-Process -FilePath $exe -ArgumentList ('--ui=classic --settings-dir "'+$settings+'" "'+$photo+'"') -WindowStyle Hidden -PassThru
   Wait-ForControl '图像 *×*'
   if($step -eq 'edit'){
    Invoke-Control '图像(I)'
    Invoke-Control '顺时针旋转 90°*'
    $slider=Find-Control 'EV'
    $slider.GetCurrentPattern([Windows.Automation.RangeValuePattern]::Pattern).SetValue(1)
    Wait-ForControl '图像 *400 × 600*+1.00 EV'
    Start-Sleep -Milliseconds 600
   }else{
    Wait-ForControl '图像 *400 × 600*+1.00 EV'
    Invoke-Control '导出'
    Wait-ForControl '高级导出目标'
    Invoke-Control '开始高级导出'
    Wait-ForControl '高级导出完成：1 张，失败 0 张*'
    $out=Join-Path $inputDir 'NefKon Exports\RGB_export.jpg'
    $img=[Drawing.Bitmap]::new($out)
    try{
     if($img.Width -ne 400 -or $img.Height -ne 600 -or $img.GetPixel(100,100).R -lt 105){throw 'Rotation or exposure was missing from output'}
    }finally{$img.Dispose()}
   }
   Close-Trial
  }
  if((Get-FileHash -LiteralPath $photo).Hash -ne $hash){throw 'Original changed'}
  Write-Result "PASS $ext RGB exposure, rotation, restart, advanced JPEG export, unchanged source."
 }finally{Close-Trial;Write-Host "Test directory: $run"}
}
