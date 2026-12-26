# The private reference is the 332 x 515 upper-left crop at 125% Windows scaling.
# Inspect actual image rows. No reference pixels are shipped in the program.
[CmdletBinding()]
param(
    [string]$Reference=(Join-Path $PSScriptRoot '..\..\research\NXStudio\screenshots\02_menus\MENU-001_FileEmpty.png'),
    [string]$Candidate='',
    [string]$ExePath=(Join-Path $PSScriptRoot '..\..\target\release\nefkon.exe'),
    [string]$WorkRoot=(Join-Path ([IO.Path]::GetTempPath()) 'NefKon-menu-landmarks'),
    [switch]$Strict
)
$ErrorActionPreference='Stop'
Add-Type -AssemblyName System.Drawing
if(!$Candidate){
    Add-Type -AssemblyName UIAutomationClient
    Add-Type -AssemblyName UIAutomationTypes
    . (Join-Path $PSScriptRoot 'reference-ui-helpers.ps1')
    $run=New-Item -ItemType Directory -Path (Join-Path $WorkRoot ([guid]::NewGuid().ToString('N')))
    $empty=New-Item -ItemType Directory -Path (Join-Path $run 'Empty')
    $Candidate=Join-Path $run 'frame.png'
    $proc=Start-Process -FilePath (Resolve-Path -LiteralPath $ExePath).Path -ArgumentList ('--capture-size=1160x780 --ui=reference --workshop-menus --capture-file-menu --capture-ui "'+$Candidate+'" "'+$empty+'"') -WindowStyle Hidden -PassThru
    try {
        Wait-ForControl '文件(F)'
        Invoke-Control '文件(F)'
        Wait-ForControl '保存调整*'
        foreach($caption in '图像(I)','调整(A)','重命名照片 F2','保存调整*','另存为…*','打印    Ctrl+P'){
            $element=Find-Control $caption
            if(!$element -or $element.Current.IsEnabled){throw "Expected disabled: $caption"}
        }
        foreach($caption in '传输照片…','打开方式(W)*','导出… Ctrl+E','页面设置*','退出    Ctrl+Q'){
            $element=Find-Control $caption
            if(!$element -or !$element.Current.IsEnabled){throw "Expected enabled: $caption"}
        }
        $timeout=(Get-Date).AddSeconds(20)
        while(!(Test-Path -LiteralPath $Candidate) -or (Get-Item -LiteralPath $Candidate).Length -lt 4096){
            if((Get-Date) -gt $timeout){throw 'Empty file menu capture timed out'}
            Start-Sleep -Milliseconds 200
        }
    } finally {
        Close-Trial
        Write-Host "Candidate: $Candidate"
    }
}
function Measure-Menu([string]$path){
    $bitmap=[Drawing.Bitmap]::new((Resolve-Path -LiteralPath $path).Path)
    try {
        if($bitmap.Width -lt 332 -or $bitmap.Height -lt 515){throw "Upper left reference region missing in $path"}
        $lines=@()
        for($y=28;$y -lt 500;$y++){
            $hits=0
            for($x=26;$x -lt 320;$x+=7){
                $c=$bitmap.GetPixel($x,$y)
                if($c.R -ge 145 -and $c.G -ge 145 -and $c.B -ge 145){$hits++}
            }
            if($hits -ge 41){
                if($lines.Count -gt 0 -and ($lines[-1].Bottom + 1) -eq $y){$lines[-1].Bottom=$y}
                else { $lines += [pscustomobject]@{Top=$y;Bottom=$y} }
            }
        }
        if($lines.Count -ne 10){throw "Expected 10 file-menu dividers, found $($lines.Count) in $path"}
        $lines | ForEach-Object {($_.Top+$_.Bottom)/2}
    } finally {$bitmap.Dispose()}
}
$ref=Measure-Menu $Reference
$test=Measure-Menu $Candidate
foreach($i in 0..9){
    [pscustomobject]@{Divider=$i+1; Reference=$ref[$i]; Candidate=$test[$i]; Delta=$test[$i]-$ref[$i]}
}
if($Strict -and (Compare-Object $ref $test)){throw 'File menu divider mismatch. Compare under the same 125% scale.'}
