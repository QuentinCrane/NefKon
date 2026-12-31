#Requires -Version 7.2
[CmdletBinding()]
param([Parameter(Mandatory)][string]$ExePath,[Parameter(Mandatory)][string]$AdapterPath,[Parameter(Mandatory)][string]$RawPath,[Parameter(Mandatory)][string]$EvidencePath,[Parameter(Mandatory)][string]$BundlePath)
$ErrorActionPreference='Stop'
[Console]::OutputEncoding=[Text.UTF8Encoding]::new()
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type -AssemblyName System.Drawing
Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class R28WindowProof {
 [StructLayout(LayoutKind.Sequential)] public struct Rect{public int L,T,R,B;}
 [DllImport("user32.dll")] static extern IntPtr SetThreadDpiAwarenessContext(IntPtr x);
 [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h,out Rect rect);
 [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr h,out Rect rect);
 [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr h,IntPtr ins,int x,int y,int w,int he,uint flags);
 [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h,IntPtr dc,uint flags);
 [DllImport("user32.dll")] static extern bool PostMessage(IntPtr h,uint msg,IntPtr w,IntPtr l);
 public static int[] Size(IntPtr h){var prior=SetThreadDpiAwarenessContext(new IntPtr(-4));try{
 Rect o,c;if(!GetWindowRect(h,out o)||!GetClientRect(h,out c))throw new Exception("window rect unavailable");
 return new[]{o.R-o.L,o.B-o.T,c.R-c.L,c.B-c.T};}finally{if(prior!=IntPtr.Zero)SetThreadDpiAwarenessContext(prior);}}
 public static void Size720(IntPtr h){var prior=SetThreadDpiAwarenessContext(new IntPtr(-4));try{if(!SetWindowPos(h,IntPtr.Zero,0,0,1280,720,0x2|0x4|0x10|0x200))throw new Exception("resize failed");}finally{if(prior!=IntPtr.Zero)SetThreadDpiAwarenessContext(prior);}}
 public static void Escape(IntPtr h){PostMessage(h,0x100,(IntPtr)0x1b,(IntPtr)0x10001);PostMessage(h,0x101,(IntPtr)0x1b,new IntPtr(unchecked((int)0xc0010001)));}
}
"@

. (Join-Path $PSScriptRoot 'reference-ui-helpers.ps1')
$exe=(Resolve-Path -LiteralPath $ExePath).Path;$worker=(Resolve-Path -LiteralPath $AdapterPath).Path
$source=(Resolve-Path -LiteralPath $RawPath).Path
$out=(New-Item -Type Directory -Force $EvidencePath).FullName
$run=(New-Item -Type Directory (Join-Path ([IO.Path]::GetTempPath()) ('NefKon-provider-ui-'+[guid]::NewGuid().ToString('N')))).FullName
$settings=Join-Path $run 'settings';$raw=Join-Path $run (Split-Path $source -Leaf);Copy-Item -LiteralPath $source -Destination $raw
$hash=(Get-FileHash -LiteralPath $source).Hash;$log=Join-Path $out 'ui.log'
$oldEnv=$env:NEFKON_EXTERNAL_RENDERER;Remove-Item Env:NEFKON_EXTERNAL_RENDERER -ErrorAction SilentlyContinue
function Find-Action([string]$name){
    foreach($el in @(Get-Controls|Where-Object {$_.Current.Name -like $name -and $_.Current.IsEnabled})){
        foreach($type in @([Windows.Automation.InvokePattern]::Pattern,[Windows.Automation.SelectionItemPattern]::Pattern,[Windows.Automation.TogglePattern]::Pattern)){
            $p=$null;if($el.TryGetCurrentPattern($type,[ref]$p)){return @{action=$p;type=$type}}
        }
    };return $null
}
function Click-Action([string]$name){
    $deadline=(Get-Date).AddSeconds(25)
    do{$a=Find-Action $name;if($a){break};Start-Sleep -Milliseconds 150}while((Get-Date)-lt$deadline)
    if(!$a){throw "No control $name; $(@(Get-Controls|ForEach-Object {$_.Current.Name}) -join ', ')"}
    switch($a.type.Id){
        ([Windows.Automation.InvokePattern]::Pattern.Id){$a.action.Invoke()}
        ([Windows.Automation.SelectionItemPattern]::Pattern.Id){$a.action.Select()}
        ([Windows.Automation.TogglePattern]::Pattern.Id){$a.action.Toggle()}
    }
    Start-Sleep -Milliseconds 350;Write-Result "Invoked $name"
}
function Start-App{
    $script:proc=Start-Process -FilePath $exe -RedirectStandardError (Join-Path $out ('stderr-'+[guid]::NewGuid().ToString('N')+'.log')) -RedirectStandardOutput (Join-Path $out ('stdout-'+[guid]::NewGuid().ToString('N')+'.log')) -ArgumentList ('--view=single --ui=reference --settings-dir "'+$settings+'" "'+$raw+'"') -WindowStyle Hidden -PassThru
    Wait-ForControl 'RAW 显影*'
}
function Open-Setup{
    Click-Action '编辑*';Click-Action '选项*';Wait-ForControl '界面与辅助功能'
    Click-Action '处理与元数据';Wait-ForControl '可选原厂 SDK 接入'
}
function Set-Path([string]$value){
    $els=@(Get-Controls|Where-Object {$_.Current.IsEnabled -and $_.Current.ControlType.ProgrammaticName -eq 'ControlType.Edit'})
    $candidates=@()
    foreach($el in $els){
        $p=$null;if($el.TryGetCurrentPattern([Windows.Automation.ValuePattern]::Pattern,[ref]$p)){
            $candidates+=@{el=$el;pat=$p}
        }
    }
    $specific=@($candidates|Where-Object {$_.el.Current.Name -match '适配器|完整路径'})
    if($specific.Count-eq1){$candidate=$specific[0]}
    elseif($candidates.Count-eq1){$candidate=$candidates[0]}
    else{throw "Ambiguous editable fields: $(@($candidates|ForEach-Object {$_.el.Current.Name}) -join ', ')"}
    $candidate.pat.SetValue($value);Start-Sleep -Milliseconds 300
}
function Capture-Guide($name){
    $h=[NefKonTrialWindow]::Find($proc);if($h-eq[IntPtr]::Zero){throw 'No isolated app window'}
    $sz=[R28WindowProof]::Size($h)
    $b=[Drawing.Bitmap]::new($sz[0],$sz[1]);$g=[Drawing.Graphics]::FromImage($b)
    try{$dc=$g.GetHdc();try{$ok=[R28WindowProof]::PrintWindow($h,$dc,2)}finally{$g.ReleaseHdc($dc)}
      if(!$ok){throw 'Window capture failed'}
      $b.Save((Join-Path $out "$name.png"),[Drawing.Imaging.ImageFormat]::Png)
    }finally{$g.Dispose();$b.Dispose()}
}
try{
    Start-App;Open-Setup
    Click-Action '接入教程';Wait-ForControl '1. 从官网获取并安装本地 Nikon SDK。'
    Capture-Guide 'guide-empty'
    Click-Action '接入教程'
    $fake=Join-Path $run 'SDK-Setup.exe';'not a PE executable'|Set-Content -LiteralPath $fake
    Set-Path $fake;Click-Action '我已获得本地 SDK 和适配器的使用授权';Click-Action '验证并接入'
    Wait-ForControl '*接入失败*'
    Write-Result 'PASS invalid executable rejected by app'
    Set-Path ((Resolve-Path -LiteralPath $BundlePath).Path);Click-Action '验证并接入'
    Wait-ForControl '*验证成功*'
    $config=Join-Path $settings 'external-renderer.toml'
    if(!(Test-Path -LiteralPath $config)){throw 'Provider configuration not created'}
    Copy-Item -LiteralPath $config -Destination (Join-Path $out 'enrolled.toml')
    if((Get-Content -LiteralPath $config -Raw) -notmatch 'local-provider'){throw 'ZIP path not persisted under user settings'}
    Write-Result 'PASS actual GUI ZIP import and enrollment'
    Set-Path '';Capture-Guide 'guide-ready'
    Close-Trial
    $capture=Join-Path $out 'attached-normal-start.png'
    $script:proc=Start-Process -FilePath $exe -RedirectStandardError (Join-Path $out ('stderr-'+[guid]::NewGuid().ToString('N')+'.log')) -RedirectStandardOutput (Join-Path $out ('stdout-'+[guid]::NewGuid().ToString('N')+'.log')) -ArgumentList ('--view=single --ui=reference --capture-exit --capture-ui "'+$capture+'" --settings-dir "'+$settings+'" "'+$raw+'"') -WindowStyle Hidden -PassThru
    if(!$proc.WaitForExit(90000)-or $proc.ExitCode-ne0 -or !(Test-Path $capture)){throw 'Normal attached capture failed'}
    $prefs=Get-Content -LiteralPath (Join-Path $settings 'preferences.toml') -Raw
    if($prefs-notmatch 'automatic_engine\s*=\s*true'){throw 'Automatic preference not persisted'}
    Write-Result 'PASS normal startup capture and persisted automatic mode'
    Start-App;Open-Setup;Wait-ForControl '*NefKon Local RAW SDK*';Click-Action '断开本地 SDK'
    $text=Get-Content -LiteralPath $config -Raw
    if($text-notmatch 'enabled\s*=\s*false'){throw 'Disconnect not saved'}
    Copy-Item -LiteralPath $config -Destination (Join-Path $out 'disconnected.toml')
    Close-Trial;Start-App;Open-Setup
    Wait-ForControl '*已断开*'
    Write-Result 'PASS provider disconnected after reopen'
    if($hash-ne(Get-FileHash $source).Hash -or $hash-ne(Get-FileHash $raw).Hash){throw 'RAW changed'}
    Write-Result 'ALL_PROVIDER_UI_PASS'
}finally{
    try{Close-Trial}catch{if($script:proc -and !$script:proc.HasExited){Stop-Process -Id $script:proc.Id}}
    if($null-ne$oldEnv){$env:NEFKON_EXTERNAL_RENDERER=$oldEnv}
    $run|Set-Content -LiteralPath (Join-Path $out 'trial-path.txt') -Encoding utf8
}
exit 0

