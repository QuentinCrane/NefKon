[CmdletBinding()]
param([string]$WorkRoot=(Join-Path ([System.IO.Path]::GetTempPath()) 'NefKon-Metadata-GUI'),[string]$ExePath='', [string]$LabPath='')
$ErrorActionPreference='Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
$workspace=Split-Path (Split-Path $PSScriptRoot -Parent) -Parent
if(!$ExePath){$ExePath=Join-Path $workspace 'target\release\nefkon.exe'}
if(!$LabPath){$LabPath=Join-Path $workspace 'target\release\nefkon-lab.exe'}
$exe=(Resolve-Path $ExePath).Path
$lab=(Resolve-Path $LabPath).Path
$root=New-Item -ItemType Directory -Path (Join-Path $WorkRoot ([guid]::NewGuid().ToString('N')))
$src1=Join-Path $root 'DSC_4301.NEF'
Copy-Item (Join-Path $workspace 'samples\DSC_4301.NEF') $src1
$sourceHash=(Get-FileHash $src1).Hash
$dst=New-Item -ItemType Directory -Path (Join-Path $root 'output')
$log=Join-Path $root 'metadata.txt'
function note($s){$s|Tee-Object -FilePath $log -Append}
function elems{$script:proc.Refresh();$w=[Windows.Automation.AutomationElement]::FromHandle($proc.MainWindowHandle);$w.FindAll([Windows.Automation.TreeScope]::Descendants,[Windows.Automation.Condition]::TrueCondition)}
function find($n){@(elems|Where-Object{$_.Current.Name-eq$n})[-1]}
function matching($p){@(elems|Where-Object{$_.Current.Name-like$p})}
function waitfor([scriptblock]$check,[string]$label){$end=(Get-Date).AddSeconds(45);while((Get-Date)-lt$end){try{if(& $check){return}}catch{};Start-Sleep -Milliseconds 250};throw "Timeout: $label"}
function click($n){Write-Host "Click: $n";$e=find $n;if(!$e){throw "Missing $n"};$p=$null;if($e.TryGetCurrentPattern([Windows.Automation.InvokePattern]::Pattern,[ref]$p)){$p.Invoke()}elseif($e.TryGetCurrentPattern([Windows.Automation.SelectionItemPattern]::Pattern,[ref]$p)){$p.Select()}elseif($e.TryGetCurrentPattern([Windows.Automation.TogglePattern]::Pattern,[ref]$p)){$p.Toggle()}else{throw "No action $n / $($e.Current.ControlType.ProgrammaticName)"};Start-Sleep -Milliseconds 300}
function txt($n,$value){Write-Host "Set: $n";$e=@(elems|Where-Object{$_.Current.Name-eq$n-and$_.Current.ControlType.ProgrammaticName-eq"ControlType.Edit"})[0];if(!$e){throw "Missing text input $n"};$e.GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern).SetValue($value);Start-Sleep -Milliseconds 250}
$settings=Join-Path $root 'settings'
function startapp{$script:proc=Start-Process -FilePath $exe -ArgumentList ('--settings-dir "'+$settings+'" "'+$src1+'"') -WindowStyle Hidden -PassThru;waitfor {find '导出'} 'workspace'}
function stopapp{if(!$proc.HasExited){[void]$proc.CloseMainWindow();[void]$proc.WaitForExit(8000)}}
try {
 $sourceMeta=(& $lab metadata $src1 | Out-String)
 if($LASTEXITCODE-ne0 -or $sourceMeta-notmatch 'NIKON Z 30'){throw "Invalid source metadata"}
 foreach($variant in @('JPEG','TIFF 16 位')) {
  startapp
  click '导出';waitfor {find '高级导出目标'} 'dialog'
  if($variant-ne'JPEG'){click $variant; if(!(find 'LZW 压缩')){click $variant};waitfor {find 'LZW 压缩'} 'TIFF selection'}
  click '保留标准拍摄 EXIF（不含 GPS、序列号和 MakerNote）'; if($variant-ne'JPEG' -and !(find 'LZW 压缩')){throw 'format lost after EXIF toggle'}
  click '限制长边'
  txt '高级导出目标' $dst.FullName
  click '开始高级导出';waitfor {matching '高级导出完成：1 张，失败 0 张*'} 'actual export'
  $ext=if($variant-eq'JPEG'){'jpg'}else{'tif'}
  $output=Join-Path $dst ('DSC_4301_export.'+$ext)
  if(!(Test-Path $output)){throw 'no export'}
  $xmp=(& $lab embedded-xmp $output|Out-String)
  if($LASTEXITCODE -ne 0 -or $xmp.Trim() -ne 'No embedded XMP'){throw 'Unexpected XMP in EXIF-only output'}
  $m=(& $lab metadata $output|Out-String)
  if($LASTEXITCODE-ne0){throw 'cannot read generated EXIF'}
  foreach($field in @('make','model','lens','time','iso','shutter','aperture','focal')) {
   $rx= [regex]::Escape($field)+': (".*?"|Some\([^)]*\)|None)'
   $x=[regex]::Match($sourceMeta,$rx);$y=[regex]::Match($m,$rx)
   if(!$x.Success-or!$y.Success){throw "missing $field"}
   if($field-in@('shutter','aperture','focal')){
    $a=[double]($x.Groups[1].Value -replace 'Some\((.+)\)','$1');$b=[double]($y.Groups[1].Value -replace 'Some\((.+)\)','$1')
    if([math]::Abs($a-$b)-gt0.000001){throw "rational $field"}
   } elseif($x.Groups[1].Value-ne$y.Groups[1].Value){throw "changed $field"}
  }
  if($m-notmatch 'focus: None, orientation: 1'){throw 'orientation or private focus leaked'}
  note "PASS: $variant exported via GUI with eight standard fields, orient=1, no MakerNote AF."
  stopapp
 }
 if((Get-FileHash $src1).Hash-ne$sourceHash){throw 'raw changed'}
 note 'PASS: source RAW SHA256 unchanged.'
}finally{if($script:proc){stopapp};Write-Output "Metadata test folder: $($root.FullName)"}
