[CmdletBinding()]
param([Parameter(Mandatory)][string]$ReferenceRoot,
 [string]$LabPath=(Join-Path $PSScriptRoot '..\..\target\release\nefkon-lab.exe'),
 [string]$Source=(Join-Path $PSScriptRoot '..\..\samples\DSC_4301.NEF'),
 [switch]$Formal)
$ErrorActionPreference='Stop'
$PSNativeCommandUseErrorActionPreference=$false
$lab=(Resolve-Path -LiteralPath $LabPath).Path
$work=New-Item -ItemType Directory -Path (Join-Path ([IO.Path]::GetTempPath()) ('NefKon-rgb16-'+[guid]::NewGuid().ToString('N')))
$log=Join-Path $work 'evidence.txt'
$profile=Join-Path $env:WINDIR 'System32\spool\drivers\color\sRGB Color Space Profile.icm'
$name=Split-Path $Source -Leaf
$copy=Join-Path $work 'estimate'
$photo=Join-Path $copy $name
$recipe=Join-Path $copy "NefKon Edits\$name.toml"
$inputHash=(Get-FileHash -LiteralPath $Source).Hash
"Evidence: $work"
"input SHA256 $inputHash"|Set-Content -LiteralPath $log
function Invoke-Lab([string[]]$Arguments,[switch]$AllowDifference){
 $lines=& $lab @Arguments 2>&1
 $code=$LASTEXITCODE
 ($Arguments -join ' ')|Add-Content -LiteralPath $log
 $lines|Add-Content -LiteralPath $log
 $text=$lines -join [Environment]::NewLine
 if($code -ne 0 -and !($AllowDifference -and $code -eq 1 -and $text.Contains('changed_pixels:'))){throw "Lab error, see $log"}
 $text
}
$null=Invoke-Lab @('estimate-camera',$Source,$copy)
$settings=[IO.File]::ReadAllText($recipe)
if(!$settings.Contains('[edits.camera_fit]')){throw 'Missing estimate'}
$evLine=[regex]::new('(?m)^ev = 0\.0\r?$')
$strict=$true
$metrics=@(foreach($ev in 0,1){
 $reference=Join-Path $ReferenceRoot $(if($ev){'plus-1.tif'}else{'zero-1.tif'})
 $refHash=(Get-FileHash -LiteralPath $reference).Hash
 "NX ev=$ev SHA256 $refHash"|Add-Content -LiteralPath $log
 $updated=$evLine.Replace($settings,"ev = $ev.0",1)
 if($ev -and $updated -eq $settings){throw 'Cannot change exposure'}
 [IO.File]::WriteAllText($recipe,$updated)
 foreach($mode in 'baseline','estimated'){
    $file=Join-Path $work "$mode-$ev.tif"
    if($mode -eq 'baseline'){
        $null=Invoke-Lab @('render-with','rust',$photo,"$ev",$file,$profile)
    }else{
        $null=Invoke-Lab @('render-recipe',$photo,$file,$profile)
    }
    $stats=Invoke-Lab @('diagnose',$reference,$file)
    $check=Invoke-Lab @('compare',$reference,$file) -AllowDifference
    $mae=@([regex]::Matches($stats,'mae: ([0-9.]+)')|ForEach-Object {[double]$_.Groups[1].Value})
    if($mae.Count -ne 3 -or $stats -notmatch 'pixel_max_p95: (\d+)'){throw 'Cannot parse errors'}
    $p95=[int]$Matches[1]
    if($check -notmatch 'icc_equal_and_present=(true|false).*changed_pixels: (\d+), max_delta: (\d+)'){throw 'Cannot parse strict comparison'}
    $icc=$Matches[1] -eq 'true'
    $changed=[int]$Matches[2]
    $max=[int]$Matches[3]
    if($mode -eq 'estimated' -and (!$icc -or $changed -or $max -or $check.Contains('mismatch'))){$strict=$false}
    [pscustomobject]@{EV=$ev;Mode=$mode;MeanAbsoluteError=($mae|Measure-Object -Average).Average;P95=$p95;ChangedPixels=$changed;MaxDelta=$max;ICC=$icc}
 }
 if($refHash -ne (Get-FileHash -LiteralPath $reference).Hash){throw 'Reference changed'}
})
[IO.File]::WriteAllText($recipe,$settings)
$metrics|Export-Csv (Join-Path $work 'metrics.csv')
$metrics|Format-Table -AutoSize
if((Get-FileHash -LiteralPath $Source).Hash -ne $inputHash -or (Get-FileHash -LiteralPath $photo).Hash -ne $inputHash){throw 'Changed sensor file'}
"Both estimated outputs match the reference pixels and ICC: $strict"
if($Formal -and !$strict){throw 'Pixel or ICC mismatch, formal comparison failed.'}
foreach($ev in 0,1){
 $before,$after=@($metrics|Where-Object EV -eq $ev)
 if($after.ChangedPixels -and ($after.MeanAbsoluteError -ge $before.MeanAbsoluteError -or $after.P95 -ge $before.P95)){throw "No measurable improvement at $ev EV"}
}
