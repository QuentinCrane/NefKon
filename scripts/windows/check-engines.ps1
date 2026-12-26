[CmdletBinding()]
param(
 [string]$Source=(Join-Path $PSScriptRoot '..\..\samples\DSC_4301.NEF'),
 [string]$ReferenceRoot='',
 [string]$WorkRoot=(Join-Path ([System.IO.Path]::GetTempPath()) 'NefKon-engine-check')
)
$ErrorActionPreference='Stop'
$PSNativeCommandUseErrorActionPreference=$false
$repo=Split-Path (Split-Path $PSScriptRoot -Parent) -Parent
$lab=(Resolve-Path (Join-Path $repo 'target\release\nefkon-lab.exe')).Path
$dir=New-Item -ItemType Directory -Path (Join-Path $WorkRoot ([guid]::NewGuid().ToString('N')))
$raw=Join-Path $dir 'DSC_4301.NEF'
$profile=Join-Path $env:WINDIR 'System32\spool\drivers\color\sRGB Color Space Profile.icm'
Copy-Item -LiteralPath $Source -Destination $raw
$report=Join-Path $dir 'report.txt'
function log($t) { $t | Add-Content -LiteralPath $report; Write-Host ($t -join [Environment]::NewLine) }
function run([string[]]$a,[int]$code=0) {
 $output=& $lab @a 2>&1;$actual=$LASTEXITCODE
 log ($a -join ' ');log $output
 if($actual-ne$code){throw "Expected exit $code, got $actual"}
 return ($output -join [Environment]::NewLine)
}
try {
 $null=run @('engines')
 $r=Join-Path $dir 'rust-0.tif';$a=Join-Path $dir 'auto-0.tif';$x=Join-Path $dir 'missing-alternate.tif';$one=Join-Path $dir 'rust-1.tif'
 $value=run @('render-with','rust',$raw,'0',$r,$profile)
 if($value -notmatch 'engine=rust fallback=None'){throw 'wrong Rust engine'}
 $value=run @('render-with','auto',$raw,'0',$a,$profile)
 if($value-notmatch 'engine=rust fallback=Some\("no alternate provider registered"\)'){throw 'missing fallback indication'}
 $value=run @('render-with','alternate',$raw,'0',$x,$profile) 1
 if((Test-Path -LiteralPath $x)-or($value-notmatch 'no alternate provider registered')){throw 'strict mode silently used an engine'}
 $value=run @('compare',$r,$a)
 if($value-notmatch 'changed_pixels: 0, max_delta: 0'){throw 'Rust and auto differ'}
 if($ReferenceRoot){
  $null=run @('render-with','rust',$raw,'1',$one,$profile)
  foreach($pair in @(@('zero-1.tif',$r),@('plus-1.tif',$one))){
   $ref=Join-Path $ReferenceRoot $pair[0]
   $null=run @('diagnose',$ref,$pair[1])
   $null=run @('compare',$ref,$pair[1]) 1
  }
 }
 if((Get-FileHash -LiteralPath $Source).Hash-ne(Get-FileHash -LiteralPath $raw).Hash){throw 'input changed'}
 log 'PASS: explicit Rust, automatic fallback, strict refusal, same pixels and immutable source.'
} finally { Write-Output "Test folder retained: $($dir.FullName)" }
