[CmdletBinding()]
param(
 [string]$Source=(Join-Path $PSScriptRoot '..\samples'),
 [string]$WorkRoot=(Join-Path ([System.IO.Path]::GetTempPath()) 'NefKon-view-check')
)
$ErrorActionPreference='Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
$repo=Split-Path $PSScriptRoot -Parent;$exe=(Resolve-Path (Join-Path $repo 'target\release\nefkon.exe')).Path
$d=New-Item -ItemType Directory -Path (Join-Path $WorkRoot ([guid]::NewGuid().ToString('N')))
$names=@('DSC_4301.NEF','DSC_4333.NEF','DSC_4335.NEF','DSC_4345.NEF')
foreach($n in $names){Copy-Item -LiteralPath (Join-Path $Source $n) -Destination $d}
$raw=Join-Path $d 'DSC_4301.NEF';$log=Join-Path $d 'views.txt'
function note($t){$t|Tee-Object -FilePath $log -Append}
function elements{$script:proc.Refresh();$ar=[Windows.Automation.AutomationElement]::FromHandle($proc.MainWindowHandle);$ar.FindAll([Windows.Automation.TreeScope]::Descendants,[Windows.Automation.Condition]::TrueCondition)}
function find($n){@(elements|Where-Object {$_.Current.Name -eq $n})[0]}
function matching($pattern){@(elements|Where-Object {$_.Current.Name -like $pattern})}
function until([scriptblock]$check,$label){
 $end=(Get-Date).AddSeconds(100);while((Get-Date)-lt$end){try{if(& $check){return}}catch{};Start-Sleep -Milliseconds 300};throw "Timeout: $label"
}
function activate($e,$label){
 if(!$e){throw "Missing: $label"}
 $obj=$null
 if($e.TryGetCurrentPattern([Windows.Automation.InvokePattern]::Pattern,[ref]$obj)){$obj.Invoke()}
 elseif($e.TryGetCurrentPattern([Windows.Automation.SelectionItemPattern]::Pattern,[ref]$obj)){$obj.Select()}
 elseif($e.TryGetCurrentPattern([Windows.Automation.TogglePattern]::Pattern,[ref]$obj)){$obj.Toggle()}
 else{throw "No supported activation pattern for $label / $($e.Current.ControlType.ProgrammaticName)"}
 Start-Sleep -Milliseconds 400
}
function click($n){activate (find $n) $n}
function clicked_match($pattern){activate ((matching $pattern)[0]) $pattern}
$script:proc=Start-Process -FilePath $exe -ArgumentList ('--engine=auto "'+$raw+'"') -WindowStyle Hidden -PassThru
try {
 until {matching 'RAW 显影*'} 'single preview'
 click '缩略图网格';until { (matching '照片 DSC_*').Count -ge 4 } 'thumbnail grid'
 note 'PASS: thumbnail grid real four-file gallery.'
 click '缩略图列表';until {matching '文件名*类型*评级*标签'} 'thumbnail list'
 note 'PASS: thumbnail list has columns.'
 click '图像查看器';until {matching 'RAW 显影*'} 'single'
 note 'PASS: single image viewer.'
 click '两张图像';until { (matching '*DSC_*.NEF*已就绪*').Count -ge 2 } 'two live panes'
 clicked_match '2*DSC_4333.NEF*已就绪*';click '信息';until {find 'DSC_4333.NEF'} 'second pane is active'
 note 'PASS: two independently rendered RAW panes, second can become active.'
 click '四张图像';until { (matching '*DSC_*.NEF*已就绪*').Count -ge 4 } 'four live panes'
 clicked_match '4*DSC_4301.NEF*已就绪*';until {find 'DSC_4301.NEF'} 'fourth pane active'
 # assign a different actual RAW into active fourth frame via the filmstrip
 click '照片 DSC_4335.NEF';until {matching '4*DSC_4335.NEF*已就绪*'} 'independent fourth pane reassignment'
 note 'PASS: four panes and per-pane filmstrip assignment.'
 click '调整';click '高级设定';$s=@(elements|Where-Object{$_.Current.Name -eq 'EV' -and $_.Current.ControlType.ProgrammaticName -eq 'ControlType.Slider'})[0]
 $s.GetCurrentPattern([Windows.Automation.RangeValuePattern]::Pattern).SetValue(0.5)
 until {matching 'RAW 显影*+0.50 EV*'} 'pre-existing active adjustment'
 click '调整前后';until { (matching '调整前*+0.50 EV*已就绪*').Count -ge 1 -and (matching '调整后*已就绪*').Count -ge 1 } 'before/after entered baseline'
 $s=@(elements|Where-Object{$_.Current.Name -eq 'EV' -and $_.Current.ControlType.ProgrammaticName -eq 'ControlType.Slider'})[0]
 $s.GetCurrentPattern([Windows.Automation.RangeValuePattern]::Pattern).SetValue(1.0)
 until {matching 'RAW 显影*+1.00 EV*'} 'adjusted after view'
 until {matching '调整前*+0.50 EV*已就绪*'} 'before retains entering baseline'
 click '显示无调整原始基准';until {matching '调整前*独立无编辑基准*已就绪*'} 'optional unadjusted baseline'
 click '显示无调整原始基准';until {matching '调整前*+0.50 EV*已就绪*'} 'restore entering baseline'
 note 'PASS: same RAW before/after, entering baseline remains +0.50 while after +1.00; original baseline toggles and restores.'
 click '全屏';until {find '退出全屏 Esc'} 'full frame mode';click '退出全屏 Esc';until {find '缩略图网格'} 'leave full frame'
 note 'PASS: full frame and return; normal workspace restored.'
 foreach($n in $names){if((Get-FileHash -LiteralPath (Join-Path $d $n)).Hash-ne(Get-FileHash -LiteralPath (Join-Path $Source $n)).Hash){throw "Source changed: $n"}}
 note 'PASS: original RAW copies and source files unchanged.'
}finally{
 if(!$proc.HasExited){[void]$proc.CloseMainWindow();[void]$proc.WaitForExit(8000)}
 Write-Output "View test folder retained: $($d.FullName)"
}
