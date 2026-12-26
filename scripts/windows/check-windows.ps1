#Requires -Version 7.2
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Setup,[string]$PreviousSetup,[string]$CompareBuild=(Join-Path $PSScriptRoot '..\..\target\release'))
. (Join-Path $PSScriptRoot 'trial-window.ps1')
$ErrorActionPreference='Stop'
$Setup=(Resolve-Path -LiteralPath $Setup).Path
$repo=Split-Path (Split-Path $PSScriptRoot -Parent) -Parent
$reg='HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\NefKonPreview'
$links=Join-Path ([Environment]::GetFolderPath('Programs')) 'NefKon Preview'
if((Test-Path -LiteralPath $reg) -or (Test-Path -LiteralPath $links)){throw 'A preview already exists. Run the installation test on a clean user account.'}
$work=New-Item -ItemType Directory -Path (Join-Path ([IO.Path]::GetTempPath()) ('NefKon-check-'+[guid]::NewGuid().ToString('N')))
$dest=Join-Path $work.FullName '程序 NefKon'
$sentinel=Join-Path $dest 'photo-owner.txt'
$main=Join-Path $dest 'nefkon.exe'
$uninstall=Join-Path $dest 'Uninstall.exe'
function Invoke-SetupTestProcess([string]$Path,[string]$Arguments,[switch]$ExpectFailure){
 $child=Start-Process -FilePath $Path -ArgumentList $Arguments -WindowStyle Hidden -PassThru
 if(!$child.WaitForExit(90000)){throw "Installer timeout: $Path"}
 if(($child.ExitCode -ne 0) -ne $ExpectFailure.IsPresent){throw "Unexpected installer result: $Path $($child.ExitCode)"}
}
function Install-PreviewForTest([string]$Path){
 Invoke-SetupTestProcess $Path "/S /D=$dest"
 $key=Get-ItemProperty -LiteralPath $reg
 if($key.InstallLocation -ne $dest -or $key.DisplayVersion -ne (Get-Item $main).VersionInfo.ProductVersion -or $key.DisplayVersion -ne (Get-Item -LiteralPath $Path).VersionInfo.ProductVersion){throw 'Wrong install location or version'}
 if(!(Test-Path -LiteralPath "$links\NefKon.lnk")){throw 'Start menu links missing'}
 if(!(Select-String -LiteralPath "$dest\ThirdPartyNotices.txt" -SimpleMatch 'GNU LESSER GENERAL PUBLIC LICENSE' -Quiet)){throw 'No LGPL notice'}
 if($Path -eq $Setup){
  if((Test-Path "$dest\nefkon-lab.exe") -or (Test-Path "$dest\QuickStart.txt") -or (Test-Path "$links\快速上手.lnk")){throw 'Unexpected legacy components'}
  $actual=(Get-ChildItem -LiteralPath $dest -File -Recurse | Measure-Object Length -Sum).Sum
  if([Math]::Abs($key.EstimatedSize*1KB-$actual) -gt 512KB){throw 'Invalid registered size'}
 }
 Write-Output "PASS installed $($key.DisplayVersion) in $dest"
}
$photos=New-Item -ItemType Directory -Path (Join-Path $work '相册')
Copy-Item -LiteralPath "$repo\docs\media\cover.png" -Destination $photos
$records=New-Item -ItemType Directory -Path (Join-Path $photos 'NefKon Edits')
$recipe=Join-Path $records 'cover.png.toml'
@('version = 2','[edits]','rating = 4','ev = 0.5')|Set-Content -LiteralPath $recipe -Encoding ascii
$hash=(Get-FileHash -LiteralPath $recipe).Hash
function Show-InstalledPreview([string]$Stage){
 $capture=Join-Path $work "$Stage.png"
 $app=Start-Process -FilePath $main -WorkingDirectory $dest -WindowStyle Hidden -PassThru -ArgumentList ('--settings-dir "'+$work+'\settings" --capture-ui "'+$capture+'" "'+$photos+'"')
 try{
  $deadline=(Get-Date).AddSeconds(45)
  while(!(Test-Path -LiteralPath $capture) -or (Get-Item $capture).Length -lt 4096){
   if($app.HasExited -or (Get-Date) -gt $deadline){throw 'No frame from installed application'}
   Start-Sleep -Milliseconds 300
  }
  Write-Output "PASS installed app rendered $capture"
 }finally{
  if(!$app.HasExited){[void][NefKonTrialWindow]::Close($app);if(!$app.WaitForExit(10000)){throw 'Close the test window before uninstalling'}}
 }
 if((Get-FileHash -LiteralPath $recipe).Hash -ne $hash){throw 'Existing recipe changed'}
 $read=& "$CompareBuild\nefkon-lab.exe" recipe "$photos\cover.png"
 if($LASTEXITCODE -ne 0 -or $read -notmatch 'rating: 4' -or $read -notmatch 'ev: 0.5'){throw 'Cannot read previous edits'}
}
try{
 $occupied=New-Item -ItemType Directory -Path (Join-Path $work '非空目录')
 Set-Content -LiteralPath "$occupied\photo.txt" -Value 'keep'
 Invoke-SetupTestProcess $Setup "/S /D=$occupied" -ExpectFailure
 if((Test-Path $reg) -or (Get-Content "$occupied\photo.txt") -ne 'keep' -or (Test-Path "$occupied\nefkon.exe")){throw 'Occupied folder was modified'}
 Write-Output 'PASS refused non-empty first installation directory'
 if($PreviousSetup){Install-PreviewForTest $PreviousSetup;Show-InstalledPreview 'previous'}
 Install-PreviewForTest $Setup
 Set-Content -LiteralPath $sentinel -Value 'user data'
 $sentinelCreated=$true
 $busy=[IO.File]::Open($main,'Open','Read','None')
 try {
  Invoke-SetupTestProcess $Setup "/S /D=$dest" -ExpectFailure
  if(!(Test-Path $main) -or !(Test-Path $uninstall)){throw 'Busy update damaged installation'}
 }finally{$busy.Dispose()}
 Write-Output 'PASS busy executable blocked update'
 Install-PreviewForTest $Setup
 if((Get-FileHash -LiteralPath $main).Hash -ne (Get-FileHash -LiteralPath "$CompareBuild\nefkon.exe").Hash){throw 'Build mismatch: nefkon.exe'}
 Show-InstalledPreview 'upgraded'
 if($PreviousSetup){Install-PreviewForTest $PreviousSetup;Show-InstalledPreview 'rollback';Install-PreviewForTest $Setup}
}finally{
 if((Test-Path -LiteralPath $uninstall) -and (Get-ItemProperty -LiteralPath $reg -ErrorAction SilentlyContinue).InstallLocation -eq $dest){
  Invoke-SetupTestProcess $uninstall '/S'
  $until=(Get-Date).AddSeconds(45)
  while((Test-Path -LiteralPath $uninstall) -and (Get-Date) -lt $until){Start-Sleep -Milliseconds 300}
  if((Test-Path $reg) -or (Test-Path $links) -or (Test-Path $main) -or (Test-Path $uninstall)){throw 'Uninstall left application or registration behind'}
  if($sentinelCreated -and @(Get-ChildItem -LiteralPath $dest -File -Recurse).Count -ne 1){throw 'Unexpected files left by uninstall'}
  if($sentinelCreated -and (!(Test-Path -LiteralPath $sentinel) -or (Get-Content -LiteralPath $sentinel) -ne 'user data')){throw 'Foreign file removed'}
  Write-Output 'PASS uninstall removed application, registration and shortcuts, retained user data.'
 }
}
