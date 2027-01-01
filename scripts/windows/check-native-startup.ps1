#Requires -Version 7.2
<# Isolated Windows native chrome and RAW startup regression; no physical input. #>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Executable,
    [Parameter(Mandatory)][string]$Sample,
    [Parameter(Mandatory)][string]$EvidenceDirectory,
    [ValidateRange(3,10)][int]$Rounds=3,
    [ValidateSet('workshop','lightroom')][string]$Layout='workshop'
)
$ErrorActionPreference='Stop'
$exe=(Resolve-Path -LiteralPath $Executable).ProviderPath
$src=(Resolve-Path -LiteralPath $Sample).ProviderPath
if((Get-Item -LiteralPath $exe).PSIsContainer -or (Get-Item -LiteralPath $src).PSIsContainer -or [IO.Path]::GetExtension($src) -notin @('.NEF','.NRW')){throw 'Supply an executable and one RAW fixture'}
$e=[IO.Path]::GetFullPath($EvidenceDirectory)
if(Test-Path -LiteralPath $e){throw 'EvidenceDirectory must not exist; no prior results will be overwritten'}
New-Item -ItemType Directory -Path $e|Out-Null
$inputDir=Join-Path $e 'fixture';New-Item -ItemType Directory -Path $inputDir|Out-Null
$copy=Join-Path $inputDir ([IO.Path]::GetFileName($src));$sourceHash=(Get-FileHash -LiteralPath $src).Hash
Copy-Item -LiteralPath $src -Destination $copy
if((Get-FileHash -LiteralPath $copy).Hash-ne$sourceHash){throw 'Fixture copy SHA mismatch'}
$exeHash=(Get-FileHash -LiteralPath $exe).Hash
$names=@('NEFKON_STARTUP_TRACE','NEFKON_PREVIEW_TRACE','NEFKON_WINDOW_TRACE');$prior=@{}
foreach($name in $names){$prior[$name]=[Environment]::GetEnvironmentVariable($name,'Process')}
$results=@()
try {
    for($i=1;$i-le$Rounds;$i++){
        $dir=Join-Path $e "round-$i";New-Item -ItemType Directory -Path $dir|Out-Null
        $profile=Join-Path $dir 'settings';New-Item -ItemType Directory -Path $profile|Out-Null
        $env:NEFKON_STARTUP_TRACE=Join-Path $dir 'startup.tsv';$env:NEFKON_PREVIEW_TRACE=Join-Path $dir 'preview.tsv';$env:NEFKON_WINDOW_TRACE=Join-Path $dir 'window.txt'
        $png=Join-Path $dir 'preview.png';$err=Join-Path $dir 'stderr.txt'
        $args=@('--capture-size=1280x720','--capture-exit','--capture-ui',('"'+$png+'"'),'--settings-dir',('"'+$profile+'"'),'--ui-scale=125','--view=single','--engine=rust','--ui=studio',"--adjustments=$Layout",('"'+$copy+'"'))
        $clock=[Diagnostics.Stopwatch]::StartNew();$proc=Start-Process -FilePath $exe -ArgumentList $args -WindowStyle Hidden -RedirectStandardError $err -PassThru
        $peakWs=0L;$peakPrivate=0L
        while(!$proc.HasExited){
            if($clock.Elapsed.TotalSeconds-gt90){Stop-Process -Id $proc.Id -ErrorAction SilentlyContinue;throw "Round $i timed out"}
            try{$proc.Refresh();$peakWs=[Math]::Max($peakWs,$proc.WorkingSet64);$peakPrivate=[Math]::Max($peakPrivate,$proc.PrivateMemorySize64)}catch [InvalidOperationException]{}
            [Threading.Thread]::Sleep(25)
        }
        $clock.Stop()
        if($proc.ExitCode-ne0 -or !(Test-Path -LiteralPath $png)){throw "Round $i capture/exit failed"}
        $pngBytes=[IO.File]::ReadAllBytes($png);$w=[Convert]::ToInt32([Convert]::ToHexString($pngBytes[16..19]),16);$h=[Convert]::ToInt32([Convert]::ToHexString($pngBytes[20..23]),16)
        if($w-ne1280-or$h-ne720){throw "Round $i wrong image dimensions ($w x $h)"}
        $startup=@{};Get-Content -LiteralPath $env:NEFKON_STARTUP_TRACE|ForEach-Object{$parts=$_-split "`t",2;if($parts.Count-eq2){$startup[$parts[1]]=[long]$parts[0]}}
        foreach($stage in @('app creator entered','before workspace','after workspace','update entered','first preview ready')){if(!$startup.ContainsKey($stage)){throw "Round $i missing stage: $stage"}}
        $accepted=@(Get-Content -LiteralPath $env:NEFKON_PREVIEW_TRACE|Where-Object {$_-match "`taccept`t" -and $_-match "`tReady "});if($accepted.Count-ne1){throw "Round $i expected exactly one accepted ready preview"}
        $roundLine=(Get-Content -LiteralPath $env:NEFKON_WINDOW_TRACE -ErrorAction SilentlyContinue | Where-Object {$_-like 'DWM round preference accepted=*'}|Select-Object -First 1)
        $results+=[pscustomobject]@{round=$i;layout=$Layout;firstPreviewMs=$startup['first preview ready'];appCreatorMs=$startup['app creator entered'];workspaceMs=$startup['after workspace']-$startup['before workspace'];wallCaptureExitMs=$clock.ElapsedMilliseconds;sampledWorkingMiB=[Math]::Round($peakWs/1MB,2);sampledPrivateMiB=[Math]::Round($peakPrivate/1MB,2);dwmRoundReadback=$roundLine;sha256=(Get-FileHash -LiteralPath $png).Hash}
    }
    if((Get-FileHash -LiteralPath $src).Hash-ne$sourceHash -or (Get-FileHash -LiteralPath $copy).Hash-ne$sourceHash){throw 'RAW original or isolated copy changed'}
    if(Test-Path -LiteralPath (Join-Path $inputDir 'NefKon Edits')){throw 'Read-only smoke wrote an edit sidecar'}
    if((Get-FileHash -LiteralPath $exe).Hash-ne$exeHash){throw 'Executable changed during test'}
    $results|Export-Csv -LiteralPath (Join-Path $e 'results.csv')
    $results|Format-Table -AutoSize
    Write-Host "RAW SHA unchanged: $sourceHash"
    Write-Host "Executable SHA unchanged: $exeHash"
    Write-Host 'WINDOWS_NATIVE_STARTUP_PASS'
}finally{
    foreach($name in $names){if($null-eq$prior[$name]){Remove-Item "Env:$name" -ErrorAction SilentlyContinue}else{[Environment]::SetEnvironmentVariable($name,$prior[$name],'Process')}}
}
