# Read all adapters in a single counter snapshot, then sum only this process's instances.
# The dedicated and shared maxima need not occur at the same instant.
function Start-GpuSampler([Diagnostics.Process]$Process){
    $stop=[Threading.ManualResetEventSlim]::new($false)
    $worker=[PowerShell]::Create()
    try {
        $null=$worker.AddScript({
            param($processToWatch,$stop)
            $ErrorActionPreference='Stop'
            $category=[Diagnostics.PerformanceCounterCategory]::new('GPU Process Memory')
            $prefix="pid_$($processToWatch.Id)_"
            $clock=[Diagnostics.Stopwatch]::StartNew()
            while(!$stop.IsSet -and !$processToWatch.HasExited){
                $data=$category.ReadCategory()
                $dedicated=$data['Dedicated Usage']
                $shared=$data['Shared Usage']
                if(!$dedicated -or !$shared){throw 'Missing GPU Process Memory counters'}
                $localBytes=0L
                $sharedBytes=0L
                $adapters=0
                foreach($key in $dedicated.Keys){
                    if(!$key.StartsWith($prefix,[StringComparison]::OrdinalIgnoreCase)){continue}
                    if($null -eq $shared[$key]){throw 'Inconsistent GPU snapshot'}
                    $localBytes+=$dedicated[$key].RawValue
                    $sharedBytes+=$shared[$key].RawValue
                    $adapters++
                }
                if($adapters -gt 0){
                    [pscustomobject]@{
                        elapsedMs=$clock.ElapsedMilliseconds
                        instances=$adapters
                        dedicatedBytes=$localBytes
                        sharedBytes=$sharedBytes
                        combinedBytes=$localBytes+$sharedBytes
                    }
                }
                $null=$stop.Wait(100)
            }
        }).AddArgument($Process).AddArgument($stop)
        $handle=$worker.BeginInvoke()
        return @{worker=$worker;stop=$stop;handle=$handle}
    }catch{
        $worker.Dispose()
        $stop.Dispose()
        throw
    }
}

function Complete-GpuSampler($Sampler,[string]$Destination){
    $Sampler.stop.Set()
    try {
        $rows=$Sampler.worker.EndInvoke($Sampler.handle)
        if($Sampler.worker.HadErrors){throw $Sampler.worker.Streams.Error[0]}
        if(!$rows.Count -or ($rows.combinedBytes|Measure-Object -Maximum).Maximum -le 0){
            throw 'No nonzero GPU memory sample for the tested process'
        }
        $rows|Export-Csv -LiteralPath $Destination -Encoding utf8
        [pscustomobject]@{
            samples=$rows.Count
            dedicatedMiB=[math]::Round(($rows.dedicatedBytes|Measure-Object -Maximum).Maximum/1MB,1)
            sharedMiB=[math]::Round(($rows.sharedBytes|Measure-Object -Maximum).Maximum/1MB,1)
            simultaneousMiB=[math]::Round(($rows.combinedBytes|Measure-Object -Maximum).Maximum/1MB,1)
        }
    }finally{
        $Sampler.worker.Dispose()
        $Sampler.stop.Dispose()
    }
}
