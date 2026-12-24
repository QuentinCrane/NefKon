#Requires -Version 7.2
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Setup,[string]$PreviousSetup)
$ErrorActionPreference='Stop'
$Setup=(Resolve-Path -LiteralPath $Setup).Path
$repo=Split-Path $PSScriptRoot -Parent
$reg='HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\NefKonPreview'
$links=Join-Path ([Environment]::GetFolderPath('Programs')) 'NefKon Preview'
if((Test-Path -LiteralPath $reg) -or (Test-Path -LiteralPath $links)){throw 'A preview already exists. Run the installation test on a clean user account.'}
$work=New-Item -ItemType Directory -Path (Join-Path ([IO.Path]::GetTempPath()) ('NefKon-check-'+[guid]::NewGuid().ToString('N')))
$dest=Join-Path $work.FullName '程序 NefKon'
$sentinel=Join-Path $dest 'photo-owner.txt'
$main=Join-Path $dest 'nefkon.exe'
$uninstall=Join-Path $dest 'Uninstall.exe'
function Invoke-SetupTestProcess([string]$Path,[string]$Arguments){
 $child=Start-Process -FilePath $Path -ArgumentList $Arguments -WindowStyle Hidden -PassThru
 if(!$child.WaitForExit(90000) -or $child.ExitCode -ne 0){throw "Installer failed: $Path $($child.ExitCode)"}
}
function Install-PreviewForTest([string]$Path){
 Invoke-SetupTestProcess $Path "/S /D=$dest"
 $key=Get-ItemProperty -LiteralPath $reg
 if($key.InstallLocation -ne $dest -or $key.DisplayVersion -ne (Get-Item $main).VersionInfo.ProductVersion){throw 'Wrong install location or version'}
 if(!(Test-Path -LiteralPath "$links\NefKon.lnk") -or !(Test-Path -LiteralPath "$links\快速上手.lnk")){throw 'Start menu links missing'}
 if(!(Select-String -LiteralPath "$dest\ThirdPartyNotices.txt" -SimpleMatch 'GNU LESSER GENERAL PUBLIC LICENSE' -Quiet)){throw 'No LGPL notice'}
 Write-Output "PASS installed $($key.DisplayVersion) in $dest"
}
try{
 if($PreviousSetup){Install-PreviewForTest $PreviousSetup}
 Install-PreviewForTest $Setup
 Set-Content -LiteralPath $sentinel -Value 'user data'
 Install-PreviewForTest $Setup
 foreach($name in 'nefkon.exe','nefkon-lab.exe'){
  if((Get-FileHash -LiteralPath "$dest\$name").Hash -ne (Get-FileHash -LiteralPath "$repo\target\release\$name").Hash){throw "Build mismatch: $name"}
 }
 $capture=Join-Path $work 'test.png'
 $photos=New-Item -ItemType Directory -Path (Join-Path $work '相册')
 Copy-Item -LiteralPath "$repo\docs\media\cover.png" -Destination $photos
 $app=Start-Process -FilePath $main -WorkingDirectory $dest -WindowStyle Hidden -PassThru -ArgumentList ('--settings-dir "'+$work+'\settings" --capture-ui "'+$capture+'" "'+$photos+'"')
 try{
  $deadline=(Get-Date).AddSeconds(45)
  while(!(Test-Path -LiteralPath $capture) -or (Get-Item $capture).Length -lt 4096){
   if($app.HasExited -or (Get-Date) -gt $deadline){throw 'No frame from installed application'}
   Start-Sleep -Milliseconds 300
  }
  Write-Output "PASS installed app rendered $capture"
 }finally{
  if(!$app.HasExited){[void]$app.CloseMainWindow();if(!$app.WaitForExit(10000)){throw 'Close the test window before uninstalling'}}
 }
 if($PreviousSetup){Install-PreviewForTest $PreviousSetup}
}finally{
 if((Test-Path -LiteralPath $uninstall) -and (Get-ItemProperty -LiteralPath $reg -ErrorAction SilentlyContinue).InstallLocation -eq $dest){
  Invoke-SetupTestProcess $uninstall '/S'
  $until=(Get-Date).AddSeconds(45)
  while((Test-Path -LiteralPath $uninstall) -and (Get-Date) -lt $until){Start-Sleep -Milliseconds 300}
  if((Test-Path $reg) -or (Test-Path $links) -or (Test-Path $main) -or (Test-Path $uninstall)){throw 'Uninstall left application or registration behind'}
  if((Get-Content -LiteralPath $sentinel) -ne 'user data'){throw 'Foreign file removed'}
  Write-Output 'PASS uninstall removed application, registration and shortcuts, retained user data.'
 }
}
