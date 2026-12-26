# Independently check the 30-trial, full-JPEG + GPU benchmark before quoting its results.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Run,
    [ValidateRange(1,500)][int]$Iterations=30
)
$ErrorActionPreference='Stop'
$timings=@(Import-Csv -LiteralPath (Join-Path $Run 'timings.csv'))
$peaks=@(Import-Csv -LiteralPath (Join-Path $Run 'gpu-peaks.csv'))
$phases='new-process-first-ready','first-switch','revisit-1','revisit-2','revisit-3','native-100-ready','full-jpeg'
$binaries=@('candidate')
if($timings.binary -contains 'baseline'){$binaries+='baseline'}
$count=$Iterations*$binaries.Count
if($timings.Count -ne $count*$phases.Count -or $peaks.Count -ne $count){
    throw "Incomplete report: expected $count trials and $($count*$phases.Count) timings"
}
$exports=Join-Path $Run 'photos\NefKon Exports'
$files=@(Get-ChildItem -LiteralPath $exports -File -Filter '*.jpg')
if($files.Count -ne $count){throw 'JPEG count does not match the number of trials'}
Add-Type -AssemblyName System.Drawing
foreach($file in $files){
    $img=[Drawing.Image]::FromFile($file.FullName)
    try{
        if($img.Width -ne 5568 -or $img.Height -ne 3712){throw 'Expected a full-size Z30 export'}
    }finally{$img.Dispose()}
}
function Get-Percentile($Values,[double]$Fraction){
    $sorted=@($Values|ForEach-Object {[double]$_}|Sort-Object)
    $sorted[[math]::Ceiling($sorted.Count*$Fraction)-1]
}
foreach($kind in $binaries){
    $all=@($timings|Where-Object binary -eq $kind)
    $gpu=@($peaks|Where-Object binary -eq $kind)
    $intervals=[Collections.Generic.List[long]]::new()
    foreach($i in 1..$Iterations){
        $trial=@($all|Where-Object trial -eq "$i")
        if(($trial.phase -join ',') -ne ($phases -join ',')){throw "Bad phase list for $kind $i"}
        foreach($row in $trial){
            if([double]$row.ms -le 0 -or [double]$row.peakWorkingSetMiB -le 0){throw 'Missing time or memory'}
            if($row.phase -eq $phases[0]){continue}
            if(!$row.invokeMs -or !$row.afterInvokeMs -or [double]$row.invokeMs -lt 0 -or
                [double]$row.afterInvokeMs -lt 0 -or
                [double]$row.invokeMs+[double]$row.afterInvokeMs -gt [double]$row.ms+1){
                throw "Invalid time breakdown for $kind $i $($row.phase)"
            }
        }
        $peak=@($gpu|Where-Object trial -eq "$i")
        $raw=@(Import-Csv -LiteralPath (Join-Path $Run "gpu-$kind-$i.csv"))
        if($peak.Count -ne 1 -or $raw.Count -lt 2 -or $raw.Count -ne [int]$peak[0].samples){
            throw "Missing GPU samples for $kind $i"
        }
        $last=$null
        foreach($item in $raw){
            $at=[long]$item.elapsedMs
            if([int]$item.instances -lt 1 -or [long]$item.dedicatedBytes -lt 0 -or [long]$item.sharedBytes -lt 0 -or
              [long]$item.combinedBytes -ne [long]$item.dedicatedBytes+[long]$item.sharedBytes){
                throw "Invalid GPU counters for $kind $i"
            }
            if($null -ne $last){
                if($at -le $last){throw 'GPU sample timestamps out of order'}
                $intervals.Add($at-$last)
            }
            $last=$at
        }
        foreach($pair in @(@('dedicatedBytes','dedicatedMiB'),@('sharedBytes','sharedMiB'),@('combinedBytes','simultaneousMiB'))){
            $measured=[math]::Round(($raw|Measure-Object -Property $pair[0] -Maximum).Maximum/1MB,1)
            if($measured -ne [double]$peak[0].($pair[1])){throw "Bad GPU peak for $kind $i $($pair[1])"}
        }
    }
    foreach($phase in $phases){
        $group=@($all|Where-Object phase -eq $phase)
        $columns=@('ms')
        if($phase -ne $phases[0]){$columns+='invokeMs','afterInvokeMs'}
        foreach($column in $columns){
            $p50=Get-Percentile $group.$column 0.50
            $p95=Get-Percentile $group.$column 0.95
            "$kind $phase $column p50=$p50 p95=$p95"
        }
    }
    "$kind GPU sample gaps (ms) p50=$(Get-Percentile $intervals 0.5) p95=$(Get-Percentile $intervals 0.95) max=$(Get-Percentile $intervals 1)"
    "PASS $kind $Iterations trials, $($all.Count) phases, $(($gpu.samples|Measure-Object -Sum).Sum) GPU readings"
}
