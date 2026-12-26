[CmdletBinding()]
param([string]$ExePath=(Join-Path $PSScriptRoot '..\..\target\release\nefkon.exe'), [string]$WorkRoot=(Join-Path ([System.IO.Path]::GetTempPath()) 'NefKon-albums'))
$ErrorActionPreference='Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type -AssemblyName System.Drawing
$workspace=Split-Path (Split-Path $PSScriptRoot -Parent) -Parent
$exe=(Resolve-Path -LiteralPath $ExePath).Path
$root=New-Item -ItemType Directory -Path (Join-Path $WorkRoot ([guid]::NewGuid().ToString('N')))
$src=New-Item -ItemType Directory (Join-Path $root 'source')
$dst=New-Item -ItemType Directory (Join-Path $root 'destination')
$nested=New-Item -ItemType Directory (Join-Path $src '100NIKON')
function pic($p,$color){$bmp=[Drawing.Bitmap]::new(120,80);$g=[Drawing.Graphics]::FromImage($bmp);try{$g.Clear($color);$bmp.Save($p,[Drawing.Imaging.ImageFormat]::Jpeg)}finally{$g.Dispose();$bmp.Dispose()}}
$src1=Join-Path $src 'a.jpg';$src2=Join-Path $src 'b.jpg';$src3=Join-Path $nested 'c.jpg';$existing=Join-Path $dst 'a.jpg'
pic $src1 ([Drawing.Color]::RoyalBlue);pic $src2 ([Drawing.Color]::DarkOrange);pic $src3 ([Drawing.Color]::DarkGreen);pic $existing ([Drawing.Color]::Wheat)
$sourceHash=(Get-FileHash $src1).Hash;$existingHash=(Get-FileHash $existing).Hash
$log=Join-Path $root 'albums.txt'
function note($s){$s|Tee-Object -FilePath $log -Append}
function elems{$script:proc.Refresh();$w=[Windows.Automation.AutomationElement]::FromHandle($proc.MainWindowHandle);$w.FindAll([Windows.Automation.TreeScope]::Descendants,[Windows.Automation.Condition]::TrueCondition)}
function find($n){@(elems|Where-Object{$_.Current.Name-eq$n})[0]}
function matching($p){@(elems|Where-Object{$_.Current.Name-like$p})}
function waitfor([scriptblock]$check,[string]$label){$end=(Get-Date).AddSeconds(45);while((Get-Date)-lt$end){try{if(& $check){return}}catch{};Start-Sleep -Milliseconds 250};throw "Timeout: $label"}
function click($n){Write-Host "Click: $n";$e=find $n;if(!$e){throw "Missing $n"};$p=$null;if($e.TryGetCurrentPattern([Windows.Automation.InvokePattern]::Pattern,[ref]$p)){$p.Invoke()}elseif($e.TryGetCurrentPattern([Windows.Automation.SelectionItemPattern]::Pattern,[ref]$p)){$p.Select()}elseif($e.TryGetCurrentPattern([Windows.Automation.TogglePattern]::Pattern,[ref]$p)){$p.Toggle()}else{throw "No action $n / $($e.Current.ControlType.ProgrammaticName)"};Start-Sleep -Milliseconds 300}
function txt($n,$value){Write-Host "Set: $n";$e=@(elems|Where-Object{$_.Current.Name-eq$n-and$_.Current.ControlType.ProgrammaticName-eq"ControlType.Edit"})[0];if(!$e){throw "Missing text input $n"};$e.GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern).SetValue($value);Start-Sleep -Milliseconds 250}
$settings=Join-Path $root 'settings'
$raw1=Join-Path $src 'DSC_4301.NEF';$raw2=Join-Path $dst 'DSC_4345.NEF'
Copy-Item (Join-Path $workspace 'samples\DSC_4301.NEF') $raw1
Copy-Item (Join-Path $workspace 'samples\DSC_4345.NEF') $raw2
$h1=(Get-FileHash $raw1).Hash;$h2=(Get-FileHash $raw2).Hash
function startapp($p){$script:proc=Start-Process -FilePath $exe -ArgumentList ('--settings-dir "'+$settings+'" "'+$p+'"') -WindowStyle Hidden -PassThru;waitfor {find '相册'} 'initial workspace'}
function stopapp{if(!$proc.HasExited){[void]$proc.CloseMainWindow();[void]$proc.WaitForExit(8000)}}
function slider($n,$v){$e=@(elems|Where-Object{$_.Current.Name-eq$n-and$_.Current.ControlType.ProgrammaticName-eq'ControlType.Slider'})[0];if(!$e){throw "Missing slider $n"};$e.GetCurrentPattern([Windows.Automation.RangeValuePattern]::Pattern).SetValue($v);Start-Sleep -Milliseconds 750}
function choose_album{click '添加选中至测试相册'}
try{
 startapp $raw1
 click '相册';waitfor {find '新相册名称'} 'album name entry'
 txt '新相册名称' '测试相册';click '创建独立相册';waitfor {find '测试相册 (0)'} 'new album'
 choose_album;waitfor {find '测试相册 (1)'} 'first member'
 click '图像(I)';click '保护选中照片'
 $r1=Join-Path $src 'NefKon Edits\DSC_4301.NEF.toml';waitfor {(Get-Content $r1 -Raw)-match 'protected = true'} 'protection persisted'
 click '浏览器(B)';click '重命名照片 F2';txt '文件操作输入' 'PROTECTED.NEF';click '确认文件操作'
 waitfor {matching '重命名失败：*protection*'} 'protected rename rejected'
 if(!(Test-Path $raw1)){throw 'protected source missing'}
 stopapp;startapp $raw2
 click '相册';waitfor {find '测试相册 (1)'} 'album restored'
 choose_album;waitfor {find '测试相册 (2)'} 'cross-folder membership'
 click '测试相册 (2)';waitfor { (matching '照片 DSC_*').Count-ge2 } 'two virtual photos from two separate folders'
 click '照片 DSC_4301.NEF';click '高级设定';slider 'EV' 0.75
 click '调整(A)';click '复制所有调整 Ctrl+Shift+C'
 click '编辑(E)';click '全选 Ctrl+A'
 click '调整(A)';click '粘贴调整到选中照片 Ctrl+Shift+V'
 $r2=Join-Path $dst 'NefKon Edits\DSC_4345.NEF.toml'
 waitfor {$a=Get-Content $r1 -Raw;$b=Get-Content $r2 -Raw;$a-match 'ev = 0.75' -and $a-match 'protected = true' -and $b-match 'ev = 0.75' -and $b-match 'protected = false'} 'multi-photo paste preserves protection'
 click '照片 DSC_4345.NEF';click '图像(I)';click '旋转 180°'
 waitfor {(Get-Content $r2 -Raw) -match 'turns = 2'} 'rotate only second'
 click '照片 DSC_4301.NEF';slider 'EV' 1.25
 click '调整(A)';click '复制所有调整 Ctrl+Shift+C'
 click '照片 DSC_4345.NEF';click '调整(A)';click '选择性粘贴 ⏵'
 click '只选曝光值';click '粘贴勾选的调整'
 waitfor {$b=Get-Content $r2 -Raw;$b -match 'ev = 1.25' -and $b -match 'turns = 2'} 'exposure-only paste preserves target rotation'
 note 'PASS selective exposure paste preserved target rotation.'
 if((Get-FileHash $raw1).Hash-ne$h1-or(Get-FileHash $raw2).Hash-ne$h2){throw 'photo source changed'}
 note 'PASS: real virtual album persisted across restart, added independent photos from two directories, protected photo refused rename, multi-selection paste preserved photo protection and underlying RAW hashes.'
}finally{if($script:proc){stopapp};Write-Output "Album test folder: $($root.FullName)"}
