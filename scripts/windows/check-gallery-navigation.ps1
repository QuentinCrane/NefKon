[CmdletBinding()]
param(
    [string]$ExePath=(Join-Path $PSScriptRoot '..\..\target\release\nefkon.exe'),
    [string]$Source=(Join-Path $PSScriptRoot '..\..\samples'),
    [string]$WorkRoot=(Join-Path ([IO.Path]::GetTempPath()) 'NefKon-gallery-navigation'),
    [ValidateRange(1000,5000)][int]$Count=1000,
    [switch]$ReuseFixture,
    [switch]$PrepareOnly,
    [int]$TrialId
)
$ErrorActionPreference='Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type -AssemblyName System.Drawing
. (Join-Path $PSScriptRoot 'reference-ui-helpers.ps1')
$exe=(Resolve-Path -LiteralPath $ExePath).Path
$run=New-Item -ItemType Directory -Path (Join-Path $WorkRoot ([guid]::NewGuid().ToString('N')))
$log=Join-Path $run 'results.txt'
$dir=Join-Path $WorkRoot "jpeg-$Count"
$src=@(Get-ChildItem -LiteralPath $Source -Filter '*.JPG' -File | Sort-Object Name)
if(!$src.Count){throw 'No source JPEGs'}
if(!$ReuseFixture){
    $dir=New-Item -ItemType Directory -Path $dir
    # Each generated file encodes a different crop. No source files are linked or written.
    for($n=0;$n -lt $src.Count;$n++){
        $image=[Drawing.Image]::FromFile($src[$n].FullName)
        try {
            for($i=$n;$i -lt $Count;$i+=$src.Count){
                $w=1440; $h=960
                if($image.Width -lt $image.Height){$w=960;$h=1440}
                $bitmap=[Drawing.Bitmap]::new($w,$h)
                $graphics=[Drawing.Graphics]::FromImage($bitmap)
                try{
                    $j=[math]::Floor($i/$src.Count)
                    $graphics.DrawImage($image,-[int](($j*29)%319),-[int](($j*13)%253),$w+320,$h+254)
                    $bitmap.Save((Join-Path $dir ('photo-{0:D5}.jpg' -f ($i+1))),[Drawing.Imaging.ImageFormat]::Jpeg)
                }finally{$graphics.Dispose();$bitmap.Dispose()}
            }
        }finally{$image.Dispose()}
    }
}
$files=@(Get-ChildItem -LiteralPath $dir -File -Filter 'photo-*.jpg' |Where-Object {$_.Name -match '^photo-[0-9]{5}\.jpg$'})
$hashes=@($files|Get-FileHash|Select-Object -ExpandProperty Hash -Unique)
if($files.Count -ne $Count -or $hashes.Count -ne $Count){throw "Expected $Count distinct JPEGs"}
Write-Result "$Count distinct encoded JPEG crops of $($src.Count) originals, 1440 x 960 or portrait."
if($PrepareOnly){Write-Output "Fixture: $dir";return}
function Jump($button,$expected){
    Invoke-Control '显示(V)'
    Invoke-Control '快速定位*'
    $timer=[Diagnostics.Stopwatch]::StartNew()
    Invoke-Control $button
    Wait-ForControl "缩略图 $expected"
    Write-Result "PASS $button, painted thumbnail $expected after $($timer.ElapsedMilliseconds) ms including UI automation waits"
}
try{
    $timer=[Diagnostics.Stopwatch]::StartNew()
    if($TrialId){
        $candidate=Get-Process -Id $TrialId
        if($candidate.Path -ne $exe){throw 'Unexpected trial process'}
        $script:proc=$candidate
    }else{
        $script:proc=Start-Process -FilePath $exe -ArgumentList ('--ui=reference --view=grid --settings-dir "'+$run+'\settings" "'+$dir+'"') -WindowStyle Hidden -PassThru
    }
    Wait-ForControl '缩略图 photo-00001.jpg'
    if(!$TrialId){Write-Result "PASS first JPEG thumbnail after $($timer.ElapsedMilliseconds) ms"}
    $deadline=(Get-Date).AddSeconds(15)
    do {
        $names=@(Get-Controls | ForEach-Object {$_.Current.Name})
        $tiles=@($names | Where-Object {$_ -like '照片 photo-?????.jpg'})
        $painted=@($names | Where-Object {$_ -like '缩略图 photo-?????.jpg'})
        if($tiles.Count -gt 1 -and $tiles.Count -eq $painted.Count){break}
        Start-Sleep -Milliseconds 150
    }while((Get-Date) -lt $deadline)
    if($tiles.Count -le 1 -or $tiles.Count -ne $painted.Count){throw "Not all visible thumbnails loaded: $($painted.Count)/$($tiles.Count)"}
    Write-Result "PASS actual textures for all $($painted.Count) first viewport cells"
    if(Test-Path -LiteralPath (Join-Path $dir 'photo-00002-broken.jpg')){
        Wait-ForControl '缩略图读取失败 photo-00002-broken.jpg'
        Write-Result 'PASS unreadable thumbnail isolated from healthy neighbours'
    }
    $last='photo-{0:D5}.jpg' -f $Count
    Jump '下一页*Page Down' ('photo-{0:D5}.jpg' -f ($tiles.Count+1))
    Jump '最后一项*End' $last
    if(Find-Control '照片 photo-00001.jpg'){throw 'First page still in last viewport'}
    Jump '第一项*Home' 'photo-00001.jpg'
    if(Find-Control "照片 $last"){throw 'Last page still in first viewport'}
    Invoke-Control '显示(V)'
    Invoke-Control '显示缩略图信息*'
    Invoke-Control '评级和颜色标签'
    if(Find-Control '显示缩略图信息*'){Invoke-Control '显示(V)'}
    if(Find-Control 'photo-00001.jpg 选择颜色标签'){throw 'Hidden rating hit targets still active'}
    Invoke-Control '显示(V)'
    Invoke-Control '显示缩略图信息*'
    Invoke-Control '恢复默认缩略图信息'
    Wait-ForControl 'photo-00001.jpg 选择颜色标签'
    Write-Result 'PASS hide and restore thumbnail controls'
    Close-Trial
    if(Test-Path (Join-Path $dir 'NefKon Edits')){throw 'Unexpected edits'}
}catch{
    "$_ $($_.ScriptStackTrace)"|Add-Content -LiteralPath $log
    throw
}finally{
    Close-Trial
    Write-Host "Evidence: $run"
}
