[CmdletBinding()]
param([Parameter(Mandatory=$true)][string]$Source,[Parameter(Mandatory=$true)][string]$Output,[string[]]$Modes=@('grid','list','single','two','four','before','full'))
$ErrorActionPreference='Stop'
$repo=Split-Path (Split-Path $PSScriptRoot -Parent) -Parent;$exe=(Resolve-Path (Join-Path $repo 'target\release\nefkon.exe')).Path
if(!(Test-Path -LiteralPath $Source)){throw "Missing source"}
$src=(Resolve-Path -LiteralPath $Source).Path
if(Test-Path -LiteralPath $Output){throw "Output folder already exists; do not overwrite"}
New-Item -ItemType Directory -Path $Output |Out-Null
foreach($mode in $Modes){
 if($mode -notin @('grid','list','single','two','four','before','full')){throw "Unknown view $mode"}
 $path=Join-Path $Output "NefKon-$mode.png";$err=Join-Path $Output "$mode-stderr.txt"
 $flags=if($mode-eq'full'){'--view=four --full-frame'}else{"--view=$mode"}
 $p=Start-Process -FilePath $exe -ArgumentList ($flags+' --capture-ui "'+$path+'" "'+$src+'"') -WindowStyle Hidden -PassThru -RedirectStandardError $err
 try {
  $until=(Get-Date).AddSeconds(80);$done=$false
  while((Get-Date)-lt$until){
   Start-Sleep -Milliseconds 250;$p.Refresh();if($p.HasExited){throw "Test app exited in $mode"}
   if((Test-Path -LiteralPath $path) -and (Get-Item -LiteralPath $path).Length-gt4096) {Start-Sleep -Milliseconds 500;$done=$true;break}
  }
  if(!$done){throw "No screenshot: $mode, see $err"}
  "PASS: actual app frame $mode -> $path"
 }finally{if(!$p.HasExited){[void]$p.CloseMainWindow();[void]$p.WaitForExit(8000)}}
}
