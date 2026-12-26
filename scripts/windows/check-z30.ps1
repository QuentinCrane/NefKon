[CmdletBinding()]
param(
    [string] $Source = (Join-Path $PSScriptRoot '..\..\samples'),
    [string] $WorkRoot = (Join-Path ([IO.Path]::GetTempPath()) 'NefKon-Rust'),
    [string] $LabPath = (Join-Path $PSScriptRoot '..\..\target\release\nefkon-lab.exe')
)
$ErrorActionPreference = 'Stop'
$lab = $LabPath
$icc = Join-Path $env:WINDIR 'System32\spool\drivers\color\sRGB Color Space Profile.icm'
if (!(Test-Path -LiteralPath $lab -PathType Leaf)) { throw 'Build the release workspace first' }
if (!(Test-Path -LiteralPath $icc -PathType Leaf)) { throw 'Missing Windows sRGB profile' }
$run = Join-Path $WorkRoot ("z30-" + [guid]::NewGuid().ToString('N'))
$copy = New-Item -ItemType Directory -Path (Join-Path $run 'input')
$log = Join-Path $run 'lab.txt'
Write-Output "Lab directory $run"

function Get-PhotoFingerprints([string] $Folder) {
    Get-ChildItem -LiteralPath $Folder -File | Sort-Object Name | ForEach-Object {
        [pscustomobject]@{Name=$_.Name; Hash=(Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash}
    }
}

function Invoke-PhotoLab([string[]] $Arguments) {
    $output = & $lab @Arguments 2>&1
    $code = $LASTEXITCODE
    $Arguments -join ' ' | Add-Content -LiteralPath $log
    $output | Add-Content -LiteralPath $log
    if ($code -ne 0) { throw "Lab exit $code, see $log" }
    $output
}

$before = @(Get-PhotoFingerprints $Source)
if ($before.Count -ne 21 -or @($before | Where-Object Name -Like '*.NEF').Count -ne 10 -or
    @($before | Where-Object Name -Like '*.JPG').Count -ne 11) { throw 'Expected the project Z30 set of 10 NEF + 11 JPG' }
$before | Export-Csv (Join-Path $run 'before.csv')
try {
    foreach ($file in $before) { Copy-Item -LiteralPath (Join-Path $Source $file.Name) -Destination $copy }
    # Independent inspection of each Z30 MakerNote 0x004f, not a universal preset.
    $kelvin=@{4301=5100;4333=4650;4335=4800;4345=4240;4356=4850;4365=5050;4376=4170;4387=4930;4393=4230;4405=4880}
    foreach ($raw in Get-ChildItem -LiteralPath $copy -File -Filter '*.NEF') {
        $metadata = Invoke-PhotoLab @('metadata', $raw.FullName)
        $expected = $kelvin[[int]($raw.BaseName -replace '^DSC_', '')]
        foreach($field in 'dimensions: Some([5568, 3712])','white_balance: "AUTO1"','exposure_bias: Some(0.0)',"auto_kelvin: Some($expected)"){
            if(!$metadata.Contains($field)){throw "Missing '$field' for $raw"}
        }
        $probe = Invoke-PhotoLab @('probe',$raw.FullName)
        if (!($probe -match 'raw_bits=14 tiff_compression=34713') -or
            !($probe -match 'sensor=NIKON Z 30 5600x3728 cpp=1 .*samples=20876800 u16') -or
            !($probe -match 'embedded=(5568x3712|3712x5568)')) { throw "Unexpected sensor / preview $raw" }
    }
    $inputRaw = Join-Path $copy 'DSC_4301.NEF'
    $a = Join-Path $run '0.tif'
    $b = Join-Path $run '1.tif'
    $repeat = Join-Path $run '0-repeat.tif'
    Invoke-PhotoLab @('render',$inputRaw,'0',$a,$icc)
    Invoke-PhotoLab @('render',$inputRaw,'1',$b,$icc)
    Invoke-PhotoLab @('render',$inputRaw,'0',$repeat,$icc)
    Invoke-PhotoLab @('compare',$a,$repeat)
    $report = Invoke-PhotoLab @('inspect',$b)
    if (!($report -match 'RGB16 5568x3712 .*ICC=[1-9]')) {throw "Unexpected TIFF $report"}
    $difference = & $lab compare $a $b 2>&1
    $code = $LASTEXITCODE
    $difference | Add-Content -LiteralPath $log
    if ($code -ne 1 -or !($difference -match 'icc_equal_and_present=true .*changed_pixels: [1-9]')) {
        throw 'Expected a measurable exposure difference with identical ICC profiles'
    }
    Get-ChildItem -LiteralPath $run -File -Filter '*.tif' | Get-FileHash | Export-Csv (Join-Path $run 'outputs.csv')
} finally {
    $after = @(Get-PhotoFingerprints $Source)
    $after | Export-Csv (Join-Path $run 'after.csv')
    if (Compare-Object $before $after -Property Name,Hash) {throw 'Originals changed'}
    if (Compare-Object $before @(Get-PhotoFingerprints $copy) -Property Name,Hash) {throw 'Input copies differ'}
}
Write-Output 'Passed Z30 decoder, capture metadata, repeatability, exposure difference and file integrity checks. Nikon parity remains untested.'
