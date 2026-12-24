[CmdletBinding()]
param([string]$ExePath=(Join-Path $PSScriptRoot '..\artifacts\studio-ui-candidate-20261224\nefkon.exe'),[string]$Source=(Join-Path $PSScriptRoot '..\samples\DSC_4345.NEF'))
$ErrorActionPreference='Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
$exe=(Resolve-Path $ExePath).Path
$d=New-Item -ItemType Directory -Path (Join-Path ([IO.Path]::GetTempPath()) ('NefKon-Studio-UI-'+[guid]::NewGuid().ToString('N')))
$raw=Join-Path $d 'DSC_4345.NEF';Copy-Item -LiteralPath $Source -Destination $raw
$hash=(Get-FileHash -LiteralPath $raw).Hash
$recipe=Join-Path $d 'NefKon Edits\DSC_4345.NEF.toml';$log=Join-Path $d 'studio-ui.txt';$settings=Join-Path $d 'settings'
function note($t){$t|Tee-Object -FilePath $log -Append}
function elements{$script:proc.Refresh();$r=[Windows.Automation.AutomationElement]::FromHandle($proc.MainWindowHandle);$r.FindAll([Windows.Automation.TreeScope]::Descendants,[Windows.Automation.Condition]::TrueCondition)}
function find($n){@(elements|Where-Object{$_.Current.Name-eq$n})[0]}
function matching($p){@(elements|Where-Object{$_.Current.Name-like$p})}
function until([scriptblock]$check,$label){
 $end=(Get-Date).AddSeconds(70);while((Get-Date)-lt$end){try{if(& $check){return}}catch{};Start-Sleep -Milliseconds 300};throw "Timeout: $label"
}
function click($n){Write-Host "Click $n";$el=find $n;if(!$el){throw "Missing: $n"};$a=$null;if($el.TryGetCurrentPattern([Windows.Automation.InvokePattern]::Pattern,[ref]$a)){$a.Invoke()}
 elseif($el.TryGetCurrentPattern([Windows.Automation.TogglePattern]::Pattern,[ref]$a)){$a.Toggle()}elseif($el.TryGetCurrentPattern([Windows.Automation.SelectionItemPattern]::Pattern,[ref]$a)){$a.Select()}else{throw "Cannot click $n"};Start-Sleep -Milliseconds 400}
function slider($n,$v){Write-Host "Set $n to $v";$el=@(elements|Where-Object{$_.Current.Name-eq$n-and$_.Current.ControlType.ProgrammaticName-eq'ControlType.Slider'})[0];if(!$el){throw "Missing slider $n"};$el.GetCurrentPattern([Windows.Automation.RangeValuePattern]::Pattern).SetValue($v);Start-Sleep -Milliseconds 750}

function query($value){
 Write-Host "Query $value"
 $e=@(elements|Where-Object{$_.Current.Name-eq'搜索调整工具'-and$_.Current.ControlType.ProgrammaticName-eq'ControlType.Edit'})[0]
 if(!$e){throw 'search entry missing'}
 $e.GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern).SetValue($value)
 Start-Sleep -Milliseconds 400
}
function ev($expected){
 Write-Host "Verify EV $expected"
 until {
  if(!(Test-Path $recipe)){return ($expected-eq0)}
  $s=Get-Content -Raw $recipe
  $m=[regex]::Match($s,'(?m)^ev = ([-.\d]+)')
  ($m.Success -and ([math]::Abs([double]$m.Groups[1].Value-$expected)-lt0.0001))
 } ('real recipe exposure '+$expected)
 if(Test-Path $recipe){Write-Host ([regex]::Match((Get-Content -Raw $recipe),'(?m)^ev = ([-.\d]+)').Value)}
}
function startapp {
 $script:proc=Start-Process -FilePath $exe -ArgumentList ('--ui=studio --settings-dir "'+$settings+'" "'+$raw+'"') -WindowStyle Hidden -PassThru
 until {matching 'RAW 显影*'} 'actual RAW preview'
}
try {
 startapp
 until {find '搜索工具'} 'modern search toggle'
 click '搜索工具';until {find '搜索调整工具'} 'modern search'
 if(Test-Path $recipe){throw 'display alone created edit record'}
 query '曝光'
 until {find 'EV'} 'exposure filtered'
 if(find '锐化'){throw 'unrelated sharpen module visible'}
 slider 'EV' 0.75;ev 0.75
 click '增加 EV';ev 0.8
 click '减少 EV';ev 0.75
 slider '数值 EV' 1.2;ev 1.2
 click '复位 EV';ev 0
 note 'PASS: actual modern exposure slider, exact numeric control, +/- steps and reset persisted to independent recipe.'
 query '色温';until {find '白平衡预设'} 'filtered automatically expanded WB'
 if(find 'EV'){throw 'EV incorrectly visible in WB search'}
 click '白平衡预设';click '白炽灯（独立）'
 until {(Get-Content -Raw $recipe)-match 'wb_kelvin = 3000'} 'WB preset'
 click '启用白平衡';until {(Get-Content -Raw $recipe)-match 'disabled_groups = 2'} 'WB bypass'
 click '启用白平衡';until {(Get-Content -Raw $recipe)-match 'disabled_groups = 0'} 'WB re-enable'
 note 'PASS: tool search auto-opens matching WB without changing prior settings; independent group bypass preserved.'
 query 'not-a-tool';until {matching '*无匹配工具*'} 'empty search treatment'
 query '';until {find '高级设定'} 'clear restores full workspace'
 click '窗口(W)';click '工坊参照工作区'
 until {!(find '搜索调整工具') -and (find '高级设定')} 'classic switch'
 if((Get-Content -Raw $recipe)-notmatch 'wb_kelvin = 3000'){throw 'style switch altered data'}
 click '窗口(W)';click 'NefKon 现代工作区'
 until {find '搜索工具'} 'modern switch restored'
 if(!(find '搜索调整工具')){click '搜索工具';until {find '搜索调整工具'} 'search restored'}
 note 'PASS: runtime Classic/Studio style swap retains real edited WB; source/recipe unaffected by appearance.'
 click '折叠或展开调整栏';until {!(find '搜索工具')} 'hide right panel from centered handle'
 click '折叠或展开调整栏';until {find '搜索工具'} 'restore right panel'
 click '折叠或展开导航栏';until {!(find '打开文件夹')} 'hide navigation panel'
 click '折叠或展开导航栏';until {find '折叠或展开导航栏'} 'restore navigation panel'
 $z=@(matching '缩放倍率 *')[0];if(!$z){throw 'zoom dropdown missing'}
 click $z.Current.Name;click '13%';until {matching '缩放倍率 13%'} 'real fixed source physical zoom'
 click '适合窗口';note 'PASS: midpoint panel handles and fixed source 13% zoom dropdown.'
 click '焦点显示';until {matching '*已显示相机记录的焦点*'} 'focus toggle from default off'
 click '参考网格';until {matching '*参考网格*'} 'grid toggle'
 click '100% 原尺寸';until {matching 'RAW 显影*原尺寸纹理*3712×5568*'} 'native detail'
 click '适合窗口';until {(matching 'RAW 显影*原尺寸纹理*').Count-eq0} 'fit again'
 note 'PASS: bottom focus/grid, actual native portrait and fit remain available.'
 if((Get-FileHash -LiteralPath $raw).Hash-ne$hash){throw 'source RAW modified'}
 note 'PASS: input RAW SHA256 unchanged.'
}finally{if($script:proc -and !$proc.HasExited){[void]$proc.CloseMainWindow();[void]$proc.WaitForExit(8000)};Write-Output "Studio UI evidence: $($d.FullName)"}
