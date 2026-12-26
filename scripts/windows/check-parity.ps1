[CmdletBinding()]
param([switch]$Formal)
$ErrorActionPreference='Stop'
$path=Join-Path $PSScriptRoot '..\..\docs\PARITY_MATRIX.csv'
$rows=@(Import-Csv -LiteralPath $path -Encoding utf8)
if($rows.Count -lt 60){throw 'Parity matrix must cover all initial items.'}
$valid=@('passed','partial','missing','blocked-evidence','blocked-authorization')
foreach($r in $rows){
 if($r.status -notin $valid -or !$r.reference -or !$r.evidence -or !$r.next){throw "Invalid row $($r.id)"}
 if($r.status -eq 'passed' -and $r.evidence -match '^(无|暂无)'){throw "Missing proof $($r.id)"}
}
$dup=@($rows|Group-Object id|Where-Object Count -gt 1);if($dup.Count){throw 'duplicate parity ids'}
$rows|Group-Object status|Sort-Object Name|Select-Object Name,Count|Format-Table -AutoSize
$gap=@($rows|Where-Object status -ne 'passed')
Write-Output "Scope: $($rows.Count) features, $($gap.Count) strict gaps."
if($Formal -and $gap.Count){throw "FORMAL RELEASE BLOCKED: $($gap.Count) strict parity items have not passed."}
