#Requires -Version 7.2
# Local, hash-identified CC0 samples from raw.pixls.us. No downloads or source edits.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Source,
    [string]$ExePath=(Join-Path $PSScriptRoot '..\..\target\release\nefkon.exe'),
    [string]$WorkRoot=(Join-Path ([IO.Path]::GetTempPath()) 'NefKon-camera-info')
)
$ErrorActionPreference='Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
. (Join-Path $PSScriptRoot 'reference-ui-helpers.ps1')
$exe=(Resolve-Path -LiteralPath $ExePath).Path
$fixtures=@(
    # ID, SHA256, camera-recorded style, information panel dimensions, AF centre and size
    @(7765,'BA925FC9FED35A82E279EB4E102D2221E36D35A8DF3E21FB24037E0E518B715A','[A] 自动','L(3712x3712), DX 1:1','1864, 1868 · 278 × 276'),
    @(7768,'32909911193EB2A84DB377FD8FD984E2D6CA3646F678CE17932766BBFAA42BB4','[A] 自动','L(5568x3128), DX 16:9','2789, 1573 · 280 × 280'),
    @(4136,'9870248C45532080C2459F3B52CDCC4A07BC8846AD50CBB81C7C1C6DC5E36D91','[A] 自动','L(6016x4016), FX','3008, 2008 · 820 × 888'),
    @(5812,'75249C11A3A845367C7A322A1C4E7076F33C785EC2518FC6594C34C185B41161','[FL] 平面','L(5568x3712), DX','3776, 1741 · 552 × 552'),
    @(6617,'C13A8675294456B9C979E6C1E556951654F35377B2870AF2874BFB556F21CE40','[SD] 标准','L(8256x5504), FX',''),
    @(1017,'5965935729931B72CA8398041F8FC15CB0A226004DB941D1F0626CCC2C5BB5F3','[SD] 标准','3872x2592',''),
    @(1325,'9EB3DAA4E3D1C1614BCCC4C6D136C4166960F936F17C437CC4D11A5786B2DF06','[SD] 标准','4288x2848',''),
    @(2249,'00C3314F2CCF92AFF17644943E6149E8793B517C24BB2C38A15EC41F3AF109CB','[SD] 标准','4256x2832',''),
    @(2251,'44A45EB60CDE6904894B0191590256F90692474EE90DE451822C29D46A927667','[SD] 标准','4256x2832',''),
    @(3582,'C079345FC93F53A4F0D322F8DDAAE505F920C36015F25B58BEFCCAA61DB1AF31','[A] 自动','L(6048x4024), FX','3024, 1160 · 285 × 308'),
    @(3648,'B25081CF9ADCD51FEC020B6D227FF094BC0327CBD26D76BAD7E1DEE3FB4C034A','[A] 自动','L(5568x3712), DX','2784, 1856 · 272 × 319'),
    @(4337,'9B4EDD03BBB17D66EACC2A72B30F044969E67666446F3F1ED25E88BB947D4F8A','','4608x3456','')
)
$paths=@{}
foreach($photo in Get-ChildItem -LiteralPath $Source -File | Where-Object Extension -In '.NEF','.NRW'){
    $paths[(Get-FileHash -LiteralPath $photo.FullName).Hash]=$photo.FullName
}
$run=New-Item -ItemType Directory -Path (Join-Path $WorkRoot ([guid]::NewGuid().ToString('N')))
$log=Join-Path $run 'results.txt'
$photos=New-Item -ItemType Directory -Path (Join-Path $run 'samples')
$files=@{}
foreach($case in $fixtures){
    $id,$hash=$case[0..1]
    if(!$paths.ContainsKey($hash)){throw "Missing raw.pixls.us sample $id in $Source"}
    $files[$id]="$id"+[IO.Path]::GetExtension($paths[$hash]).ToUpperInvariant()
    Copy-Item -LiteralPath $paths[$hash] -Destination (Join-Path $photos $files[$id])
}
$raw=Join-Path $photos $files[$fixtures[0][0]]
$settings=Join-Path $run 'settings'
try{
    Start-Trial
    Invoke-Control '信息'
    foreach($case in $fixtures){
        $id,$hash,$style,$dimensions,$center=$case
        if($id -ne $fixtures[0][0]){Invoke-Control "照片 $($files[$id])"}
        Wait-ForControl $files[$id]
        Wait-ForControl 'RAW 显影*'
        Wait-ForControl $dimensions
        $names=@(Get-Controls | ForEach-Object {$_.Current.Name})
        $focus=@($names | Where-Object {$_ -like '对焦区域  *'})
        if($style){
            $styles=@($names | Where-Object {($_ -split '\r?\n',2)[0] -ceq $style})
            if($styles.Count -ne 1 -or $names -cnotcontains '拍摄优化校准'){throw "Sample $id missing '$style'"}
        }elseif($names -ccontains '拍摄优化校准'){throw "Sample $id retained a stale Picture Control"}
        if($center){
            if($focus.Count -ne 1 -or $focus[0] -cne "对焦区域  $center"){throw "Sample $id unexpected AF '$focus'"}
        }elseif($focus.Count){throw "Sample $id retained a stale AF area"}
        Write-Result "PASS sample $id $style $dimensions $focus"
    }
}finally{Close-Trial; Write-Host "Evidence: $run"}
foreach($case in $fixtures){
    $id,$hash=$case[0..1]
    foreach($path in $paths[$hash],(Join-Path $photos $files[$id])){
        if((Get-FileHash -LiteralPath $path).Hash -ne $hash){throw "Sample $id changed"}
    }
}
Write-Result "PASS all $($fixtures.Count) originals and copies unchanged."
