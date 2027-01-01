[CmdletBinding()]
param(
    [string]$ExePath=(Join-Path $PSScriptRoot '..\..\target\release\nefkon.exe'),
    [string]$WorkRoot=(Join-Path ([IO.Path]::GetTempPath()) 'NefKon-scale')
)
$ErrorActionPreference='Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type -AssemblyName System.Drawing
. (Join-Path $PSScriptRoot 'reference-ui-helpers.ps1')
$exe=(Resolve-Path -LiteralPath $ExePath).Path
$run=New-Item -ItemType Directory -Path (Join-Path $WorkRoot ([guid]::NewGuid().ToString('N')))
$settings=Join-Path $run 'settings'
$log=Join-Path $run 'results.txt'
$source=New-Item -ItemType Directory -Path (Join-Path $run 'photo')
$photo=Join-Path $source 'raster.jpg'
$bmp=[Drawing.Bitmap]::new(304,184)
$g=[Drawing.Graphics]::FromImage($bmp)
try {
    $g.Clear([Drawing.Color]::SteelBlue)
    $bmp.Save($photo,[Drawing.Imaging.ImageFormat]::Jpeg)
} finally { $g.Dispose(); $bmp.Dispose() }
$hash=(Get-FileHash $photo).Hash
function Start-ScaleTrial([string]$flags=''){
    $script:proc=Start-Process -FilePath $exe -ArgumentList ($flags+' --settings-dir "'+$settings+'" "'+$photo+'"') -WindowStyle Hidden -PassThru
    Wait-ForControl '文件(F)'
    Wait-ForControl '缩放倍率 *'
}
function Assert-Scale([int]$percent) {
    Wait-ForControl "界面 $percent%"
    $w=[Windows.Automation.AutomationElement]::FromHandle($proc.MainWindowHandle)
    $bounds=$w.Current.BoundingRectangle
    foreach($label in '文件(F)','导出','3★','切换照片保护','100% 原尺寸',"界面 $percent%"){
        $r=(Find-Control $label).Current.BoundingRectangle
        if(!$r -or $r.IsEmpty -or !$bounds.Contains($r)){throw "Control outside window at $percent% - $label $r"}
    }
    $width=(Find-Control '文件(F)').Current.BoundingRectangle.Width
    Write-Result "PASS $percent% - file menu width $width px, controls inside window." | Out-Host
    return $width
}
function Measure-Raster([int]$percent) {
    $shot=Join-Path $run "native-$percent.png"
    Start-ScaleTrial ('--capture-size=1920x1080 --ui-scale='+$percent+' --zoom-percent=100 --capture-ui "'+$shot+'"')
    try {
        Wait-ForControl '缩放倍率 100%'
        $end=(Get-Date).AddSeconds(20)
        while(!(Test-Path $shot) -and (Get-Date) -lt $end){Start-Sleep -Milliseconds 200}
        Start-Sleep -Milliseconds 400
        $b=[Drawing.Bitmap]::new($shot)
        try {
            if($b.Width -ne 1920 -or $b.Height -ne 1080){throw "Unexpected physical capture size at $percent%"}
            function Is-Blue($x,$y){
                $c=$b.GetPixel($x,$y)
                return ($c.B -gt 140 -and ($c.B-$c.R) -gt 80)
            }
            # Scan the main viewer, excluding the navigation preview and filmstrip.
            $xs=@(780..1580 | Where-Object {Is-Blue $_ 585})
            if(!$xs.Count){throw "No blue photo in viewer at $percent%"}
            $center=[int](($xs[0]+$xs[-1])/2)
            $ys=@(230..940 | Where-Object {Is-Blue $center $_})
            if($xs.Count -ne 304 -or $ys.Count -ne 184){throw "Photo raster $($xs.Count)x$($ys.Count) at UI $percent%"}
            Write-Result "PASS $percent% - 304x184 source remained exactly 304x184 physical pixels at 100% photo zoom."
        } finally { $b.Dispose() }
    } finally { Close-Trial }
}
try {
    Start-ScaleTrial
    $initial=Assert-Scale 125
    Invoke-Control '界面 125%'
    Invoke-Control '100% *Ctrl*'
    $base=Assert-Scale 100
    Invoke-Control '界面 100%'
    Invoke-Control '175%'
    $large=Assert-Scale 175
    if([Math]::Abs($initial-$base*1.25) -gt 2 -or [Math]::Abs($large-$base*1.75) -gt 2){throw 'Menu width did not follow scale'}
    Close-Trial
    Start-ScaleTrial
    Wait-ForControl '界面 175%'
    Invoke-Control '显示(V)'
    Invoke-Control '界面缩放*'
    Invoke-Control '150%'
    Wait-ForControl '界面 150%'
    Invoke-Control '编辑(E)'
    Invoke-Control '设置 Ctrl+K'
    Invoke-Control '推荐 125%'
    Wait-ForControl '界面 125%'
    Close-Trial
    $prefs=Join-Path $settings 'preferences.toml'
    if((Get-Content -Raw $prefs) -notmatch 'ui_scale_percent = 125'){throw 'Settings failed to persist'}
    Write-Result 'PASS scale persisted after restart. View menu and preferences applied immediately.'
    foreach($scale in 80,100,125,150,175){Measure-Raster $scale}
    Start-ScaleTrial '--capture-size=1160x780 --ui-scale=175'
    Assert-Scale 175
    Invoke-Control '折叠或展开导航栏'
    Wait-ForControl '文件夹'
    Invoke-Control '折叠或展开调整栏'
    Wait-ForControl 'XMP/IPTC'
    Close-Trial
    if((Get-FileHash $photo).Hash -ne $hash -or (Test-Path (Join-Path $source 'NefKon Edits'))){throw 'Unexpected edits'}
    if((Get-Content -Raw $prefs) -notmatch 'ui_scale_percent = 125'){throw 'Capture changed stored scale'}
    Write-Result 'PASS compact panels, source unchanged, no recipe, capture flags kept out of preferences.'
} finally { Close-Trial; Write-Host "Scale evidence: $run" }
