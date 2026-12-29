[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$SidecarDirectory,
    # The NX Studio return test adds a second master point to the 0.625 copy.
    [string]$ReturnedSidecar,
    [string]$Source = (Join-Path $PSScriptRoot '..\..\samples'),
    [string]$ExePath = (Join-Path $PSScriptRoot '..\..\target\release\nefkon.exe')
)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
. (Join-Path $PSScriptRoot 'reference-ui-helpers.ps1')
$exe = (Resolve-Path -LiteralPath $ExePath).Path
$run = New-Item -ItemType Directory -Path (Join-Path ([IO.Path]::GetTempPath()) ('NefKon-curves-'+[guid]::NewGuid().ToString('N')))
$settings = Join-Path $run 'settings'
$log = Join-Path $run 'results.txt'
$raw = Join-Path $run 'DSC_4333.NEF'
$original = Join-Path $Source 'DSC_4333.NEF'
$reference = Join-Path $SidecarDirectory 'DSC_4333.NEF.nksc'
$record = Join-Path (New-Item -ItemType Directory (Join-Path $run 'NKSC_PARAM')) 'DSC_4333.NEF.nksc'
$recipe = Join-Path (New-Item -ItemType Directory (Join-Path $run 'NefKon Edits')) 'DSC_4333.NEF.toml'
$before = (Get-FileHash -LiteralPath $reference).Hash
$sensor = (Get-FileHash -LiteralPath $original).Hash
$xml = [IO.File]::ReadAllText($reference)
$node = 'x="0.49670332670211792" y="0.75000005960464478"'
if ($xml.Split($node).Count -ne 2 -or !$xml.Contains('y="0.30797111988067627"')) {
    throw 'This test needs the Z30 CURVE-001 sidecar with master and red nodes.'
}
Copy-Item -LiteralPath $original -Destination $raw
Copy-Item -LiteralPath $reference -Destination $record
@('version = 2','[edits]','rating = 5','label = 9','ev = 0.25','saturation = 0.5') | Set-Content -LiteralPath $recipe -Encoding ascii
function Open-CurveReview {
    Invoke-Control '编辑(E)'
    Invoke-Control '核对尼康旁文件…'
    Wait-ForControl '采用曲线'
}
function Assert-CurveRecipe([string]$value) {
    $text = [IO.File]::ReadAllText($recipe)
    foreach ($expected in 'rating = 5','label = 9','ev = 0.25','saturation = 0.5','smooth_curves = true',$value,'0.307971') {
        if (!$text.Contains($expected)) {throw "Missing $expected in local recipe"}
    }
}
try {
    Start-Trial
    Invoke-Control '自动同步已关联的 NEF'
    Open-CurveReview
    Invoke-Control '采用曲线'
    Invoke-Control '保存所选到独立配方'
    Wait-ForControl '已更新独立配方*'
    Assert-CurveRecipe '0.750000'
    $importHash = (Get-FileHash -LiteralPath $recipe).Hash
    if (!(Find-Control '平滑曲线')) { Invoke-Control 'RGB / 分通道曲线' }
    Wait-ForControl '平滑曲线'
    Invoke-Control '平滑曲线'
    $deadline = (Get-Date).AddSeconds(15)
    while ([IO.File]::ReadAllText($recipe).Contains('smooth_curves') -and (Get-Date) -lt $deadline) {
        Start-Sleep -Milliseconds 200
    }
    if ([IO.File]::ReadAllText($recipe).Contains('smooth_curves')) {throw 'Linear mode not restored'}
    Invoke-Control '平滑曲线'
    $deadline = (Get-Date).AddSeconds(15)
    while ((Get-FileHash -LiteralPath $recipe).Hash -ne $importHash -and (Get-Date) -lt $deadline) {
        Start-Sleep -Milliseconds 200
    }
    if ((Get-FileHash -LiteralPath $recipe).Hash -ne $importHash) {throw 'Interpolation toggle changed imported nodes'}
    Write-Result 'PASS smooth/linear switching restored the exact imported recipe.'
    if ((Get-FileHash -LiteralPath $record).Hash -ne $before) {throw 'Read-only import wrote to sidecar'}
    Close-Trial
    Write-Result 'PASS independent import retained local edits and the complete sidecar.'

    $local = [IO.File]::ReadAllText($recipe)
    $changed = $local -replace '0\.750000[0-9]+','0.625'
    if ($changed -eq $local) {throw 'Could not change master node on the test copy'}
    [IO.File]::WriteAllText($recipe,$changed)
    Start-Trial
    Open-CurveReview
    Invoke-Control '仅曲线'
    Invoke-Control '确认关联当前照片 · 仅曲线'
    Invoke-Control '备份并写入尼康旁文件'
    $deadline = (Get-Date).AddSeconds(20)
    while ((Get-FileHash -LiteralPath $record).Hash -eq $before) {
        $names = @(Get-Controls | ForEach-Object {$_.Current.Name})
        $problem = $names | Where-Object {$_ -match '未确认同步完成|已经变化|请单独确认|独立记录不可用'}
        if ($problem -or (Get-Date) -gt $deadline) {
            $names | Set-Content -LiteralPath (Join-Path $run 'controls.txt')
            throw "Unable to write curve sidecar. $problem"
        }
        Start-Sleep -Milliseconds 250
    }
    Close-Trial
    $out = [IO.File]::ReadAllText($record)
    $newNode = 'x="0.4967033267021179" y="0.625"'
    if ($out -cne $xml.Replace($node,$newNode)) {throw 'Unexpected change outside master node'}
    $backup = Get-ChildItem -LiteralPath (Join-Path $settings 'ExposureSync\backups') -Recurse -File -Filter '*.nksc'
    if (@($backup).Count -ne 1 -or (Get-FileHash -LiteralPath $backup.FullName).Hash -ne $before) {throw 'Backup failed'}
    Assert-CurveRecipe '0.625'
    Write-Result 'PASS one changed master node, red node spelling preserved, exact original backup.'

    $incoming = $reference
    $expected = '0.750000'
    if ($ReturnedSidecar) {
        $incoming = (Resolve-Path -LiteralPath $ReturnedSidecar).Path
        $returned = [IO.File]::ReadAllText($incoming)
        $section = '&lt;points name="Curves.luminance.pointsOut"&gt;.*?&lt;/points&gt;'
        if ([regex]::Replace($out,$section,'') -cne [regex]::Replace($returned,$section,'') -or
            !$returned.Contains('x="0.85978835821151733" y="0.18115931749343872"') -or
            !$returned.Contains('y="0.625"')) {
            throw 'Expected the two-point NX Studio return fixture for DSC_4333.'
        }
        $expected = '0.859788'
    }
    $incomingHash = (Get-FileHash -LiteralPath $incoming).Hash
    Copy-Item -LiteralPath $incoming -Destination $record -Force
    Start-Trial
    $deadline = (Get-Date).AddSeconds(20)
    while (![IO.File]::ReadAllText($recipe).Contains($expected) -and (Get-Date) -lt $deadline) {
        Start-Sleep -Milliseconds 250
    }
    Assert-CurveRecipe $expected
    if ($ReturnedSidecar) {
        Assert-CurveRecipe '0.625'
        Assert-CurveRecipe '0.181159'
        if (![IO.File]::ReadAllText($recipe).Contains('count = 2')) {throw 'Missing second master point'}
    }
    Close-Trial
    if ((Get-FileHash -LiteralPath $record).Hash -ne $incomingHash -or
        (Get-FileHash -LiteralPath $incoming).Hash -ne $incomingHash) {throw 'Incoming sync rewrote sidecar'}
    if ($ReturnedSidecar) {
        Write-Result 'PASS incoming second master point saved in NX Studio, previous master, red, and unrelated local fields preserved.'
    } else {
        Write-Result 'PASS incoming curve restoration after restart, unrelated fields unchanged.'
    }
} finally {
    Close-Trial
    Write-Host "Evidence: $run"
    if ((Get-FileHash -LiteralPath $raw).Hash -ne $sensor -or (Get-FileHash -LiteralPath $original).Hash -ne $sensor -or (Get-FileHash -LiteralPath $reference).Hash -ne $before) {
        throw 'Source changed'
    }
}
