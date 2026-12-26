[CmdletBinding()]
param([string]$ExePath='', [string]$LabPath='')
$ErrorActionPreference='Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
$workspace=Split-Path (Split-Path $PSScriptRoot -Parent) -Parent
if(!$ExePath){$ExePath=Join-Path $workspace 'target\release\nefkon.exe'}
if(!$LabPath){$LabPath=Join-Path $workspace 'target\release\nefkon-lab.exe'}
$exe=(Resolve-Path $ExePath).Path
$lab=(Resolve-Path $LabPath).Path
$root=New-Item -ItemType Directory -Path (Join-Path ([IO.Path]::GetTempPath()) ('NefKon-GPS-Video-GUI-'+[guid]::NewGuid().ToString('N')))
$src1=Join-Path $root 'synthetic.jpg';$vid=Join-Path $root 'synthetic.mp4';$log=Join-Path $root 'test.txt'
$py=Join-Path $HOME 'anaconda3\python.exe'
& $py -c "from PIL import Image;from PIL.TiffImagePlugin import IFDRational;import sys;e=Image.Exif();e[34853]={1:'S',2:tuple(map(IFDRational,[12,30,0])),3:'E',4:tuple(map(IFDRational,[45,15,0])),5:bytes([1]),6:IFDRational(5)};Image.new('RGB',(1000,800),'navy').save(sys.argv[1],exif=e)" $src1
if($LASTEXITCODE-ne0){throw 'synthetic GPS setup failed'}
& ffmpeg -v error -f lavfi -i 'testsrc2=size=320x240:rate=24' -t 2 -an -c:v libx264 -y $vid
if($LASTEXITCODE-ne0){throw 'synthetic video setup failed'}
$hash=(Get-FileHash -LiteralPath $src1).Hash;$videoHash=(Get-FileHash -LiteralPath $vid).Hash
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
try{
 $videoInfo=(& $lab video-info $vid | Out-String)
 if($LASTEXITCODE-ne0-or $videoInfo-notmatch 'duration_seconds: Some\(2.0\), width: Some\(320\), height: Some\(240\)'){throw "video metadata mismatch: $videoInfo"}
 startapp
 click '信息';waitfor {find 'GPS 拍摄位置（仅本机）'} 'location disclosure'
 if(find '纬度：-12.500000°'){throw 'location shown without explicit disclosure'}
 click 'GPS 拍摄位置（仅本机）';waitfor {matching '*纬度：-12.500000*'} 'actual local GPS'
 if(!(matching '*经度：45.250000*')){throw 'GPS longitude mismatch'}
 note 'PASS: synthetic GPS revealed only in local inspector after explicit disclosure; correct signed latitude, longitude.'
 click '普通视频信息';waitfor {find '本地视频路径'} 'video dialog'
 txt '本地视频路径' $vid
 click '读取视频信息';waitfor {matching '*画面尺寸：320 × 240*'} 'video metadata'
 if(!(matching '*时长：2.000 秒*')){throw 'duration mismatch'}
 note 'PASS: actual 2-second H264 test video opened in local inspector, 320x240; no external player launched by automated test.'
 if((Get-FileHash -LiteralPath $src1).Hash-ne$hash-or(Get-FileHash -LiteralPath $vid).Hash-ne$videoHash){throw 'source modified'}
}finally{if($script:proc){stopapp};Write-Output "Location/video test folder: $($root.FullName)"}
