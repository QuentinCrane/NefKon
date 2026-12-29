#Requires -Version 7.2
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$ReferenceRoot,
    [string]$Source = (Join-Path $PSScriptRoot '..\..\samples'),
    [string]$LabPath = (Join-Path $PSScriptRoot '..\..\target\release\nefkon-lab.exe'),
    [string]$PreviousLab,
    [string]$OutputProfile,
    [ValidateSet('PT','VI')][string[]]$Controls = @('PT','VI'),
    [switch]$Formal
)
$ErrorActionPreference = 'Stop'
$lab = (Resolve-Path -LiteralPath $LabPath).Path
$profile = Join-Path $env:WINDIR 'System32\spool\drivers\color\sRGB Color Space Profile.icm'
$measure = 'measure-reference'
if ($OutputProfile) {
    $profile = (Resolve-Path -LiteralPath $OutputProfile).Path
    $measure = 'measure-reference-icc'
}
$profileHash = (Get-FileHash -LiteralPath $profile).Hash
$run = New-Item -ItemType Directory -Path (Join-Path ([IO.Path]::GetTempPath()) ('NefKon-matrix-'+[guid]::NewGuid().ToString('N')))
$report = Join-Path $run 'metrics.csv'
$estimators = [ordered]@{ current = $lab }
if ($PreviousLab) { $estimators.previous = (Resolve-Path -LiteralPath $PreviousLab).Path }
$names = @('4301','4333','4335','4345','4356','4365','4376','4387','4393','4405')
# Only the 0 EV PT/VI pairs from these photos informed the independent vivid
# adjustment. Keep both exposures of each photo in the same reporting group.
$designPhotos = @('4301','4333','4345','4356')
if (!$Controls.Count) {throw 'Select PT or VI'}
if (($Controls | Sort-Object -Unique).Count -ne $Controls.Count) {throw 'Duplicate controls'}
if ($Formal -and $Controls.Count -ne 2) {throw 'Formal comparison needs both PT and VI'}
Write-Host "Evidence: $run"
$pairs = foreach ($id in $names) {
    $photo = Get-Item -LiteralPath (Join-Path $Source "DSC_$id.NEF")
    $rawHash = (Get-FileHash -LiteralPath $photo.FullName).Hash
    foreach ($control in $Controls) {
        foreach ($ev in 0,1) {
            $ref = Get-Item -LiteralPath (Join-Path $ReferenceRoot "$control-$ev\DSC_$id.TIF")
            [pscustomobject]@{
                Id = $id; Raw = $photo.FullName; RawHash = $rawHash
                VividGroup = if ($id -in $designPhotos) { 'design' } else { 'validation' }
                Control = $control; EV = $ev; Reference = $ref.FullName
                ReferenceHash = (Get-FileHash -LiteralPath $ref.FullName).Hash
            }
        }
    }
}
if (@($pairs.ReferenceHash | Sort-Object -Unique).Count -ne $pairs.Count) {
    throw 'Duplicate reference file. Verify the exposure and Picture Control of each export.'
}
$pairs | Export-Csv (Join-Path $run 'inputs.csv')
$estimators.GetEnumerator() | ForEach-Object {
    [pscustomobject]@{Estimator=$_.Key; SHA256=(Get-FileHash -LiteralPath $_.Value).Hash}
} | Export-Csv (Join-Path $run 'estimators.csv')
foreach ($group in ($pairs | Group-Object Id)) {
    $first = $group.Group[0]
    foreach ($estimator in $estimators.GetEnumerator()) {
        $key = $estimator.Key
        $folder = Join-Path $run "$key-$($group.Name)"
        $copy = Join-Path $folder "DSC_$($group.Name).NEF"
        $fit = & $estimator.Value estimate-camera $first.Raw $folder
        if ($LASTEXITCODE -or (Get-FileHash -LiteralPath $copy).Hash -ne $first.RawHash) {
            throw "Estimate failed for $copy"
        }
        $fit | Set-Content -LiteralPath (Join-Path $folder 'measurement.txt')
        $recipe = Join-Path $folder "NefKon Edits\DSC_$($group.Name).NEF.toml"
        $recipeHash = (Get-FileHash -LiteralPath $recipe).Hash
        if ($key -eq 'current' -and $Controls -contains 'VI' -and
            [IO.File]::ReadAllText($recipe) -notmatch '(?m)^vivid_from_portrait = true\r?$') {
            throw "Missing low-contrast portrait estimate for $copy"
        }
        foreach ($pair in $group.Group) {
            # Use the same renderer and TIFF encoder to isolate changes in the estimate.
            $csv = & $lab $measure $copy $pair.Reference $profile $pair.Control $pair.EV
            if ($LASTEXITCODE) {throw "Comparison failed for $($pair.Reference)"}
            $row = $csv | ConvertFrom-Csv
            if (@($row).Count -ne 1 -or !$row.Width -or !$row.Height -or !$row.MeanAbsoluteError -or
                (Get-FileHash -LiteralPath $profile).Hash -ne $profileHash -or
                (Get-FileHash -LiteralPath $recipe).Hash -ne $recipeHash -or
                (Get-FileHash -LiteralPath $pair.Reference).Hash -ne $pair.ReferenceHash) {
                throw 'Invalid report or changed reference'
            }
            $row | Select-Object @{n='Photo';e={$pair.Id}},@{n='Estimator';e={$key}},
                @{n='Control';e={$pair.Control}},@{n='EV';e={$pair.EV}},
                @{n='VividGroup';e={$pair.VividGroup}},@{n='RecipeHash';e={$recipeHash}},
                @{n='ProfileSHA256';e={$profileHash}},@{n='ColorMode';e={$measure}},* |
                Export-Csv -LiteralPath $report -Append
            Write-Host "$key $($pair.Id) $($pair.Control) EV$($pair.EV) MAE $($row.MeanAbsoluteError) P95 $($row.P95)"
        }
        if ((Get-FileHash -LiteralPath $first.Raw).Hash -ne $first.RawHash -or
            (Get-FileHash -LiteralPath $copy).Hash -ne $first.RawHash) {throw 'RAW changed'}
    }
}
$rows = @(Import-Csv -LiteralPath $report)
if ($rows.Count -ne $pairs.Count * $estimators.Count) {throw 'Incomplete report'}
$rows | Group-Object Estimator,Control,EV | ForEach-Object {
    [pscustomobject]@{
        Group=$_.Name; Count=$_.Count
        MeanAbsoluteError=($_.Group | Measure-Object MeanAbsoluteError -Average).Average
        MeanP95=($_.Group | Measure-Object P95 -Average).Average
    }
} | Format-Table -AutoSize
$rows | Where-Object { $_.Control -eq 'VI' -and $_.VividGroup -eq 'validation' } |
    Group-Object Estimator,EV | ForEach-Object {
        [pscustomobject]@{
            VividValidation=$_.Name; Count=$_.Count
            MeanAbsoluteError=($_.Group | Measure-Object MeanAbsoluteError -Average).Average
            MeanP95=($_.Group | Measure-Object P95 -Average).Average
        }
    } | Format-Table -AutoSize
$gaps = @($rows | Where-Object { $_.Estimator -eq 'current' -and (
    $_.ChangedPixels -ne '0' -or $_.MaxDelta -ne '0' -or $_.ICC -ne 'true' -or
    $_.Orientation -ne 'true' -or $_.Compression -ne 'true'
)})
Write-Output "$($gaps.Count) of $($pairs.Count) current outputs differ. Independent styles do not certify Picture Control parity."
if ($Formal -and $gaps.Count) {throw 'Pixel, ICC, orientation or compression mismatch'}
