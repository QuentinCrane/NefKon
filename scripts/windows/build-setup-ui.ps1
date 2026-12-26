#Requires -Version 7.2
param(
 [Parameter(Mandatory)][string]$Engine,
 [Parameter(Mandatory)][string]$Destination,
 [Parameter(Mandatory)][string]$Tag,
 [Parameter(Mandatory)][string]$Numeric,
 [Parameter(Mandatory)][int]$KiB
)
$ErrorActionPreference='Stop'
$source=Join-Path $PSScriptRoot '..\..\packaging\windows'
$framework=Join-Path $env:WINDIR 'Microsoft.NET\Framework64\v4.0.30319'
$stage=Split-Path $Engine
$metadata=Join-Path $stage 'SetupInfo.cs'
@"
using System.Reflection;
[assembly: AssemblyTitle("NefKon Setup")]
[assembly: AssemblyProduct("NefKon")]
[assembly: AssemblyCompany("QuentinCrane")]
[assembly: AssemblyVersion("$Numeric")]
[assembly: AssemblyFileVersion("$Numeric")]
[assembly: AssemblyInformationalVersion("$Tag")]
internal static class SetupInfo { internal const int KiB = $KiB; }
"@ | Set-Content -LiteralPath $metadata -Encoding utf8BOM
# Only the installer uses this photo. Encode it once at package time.
Add-Type -AssemblyName System.Drawing
$photo=Join-Path $stage 'summit.jpg'
$img=[Drawing.Image]::FromFile("$source\summit.png")
$opts=[Drawing.Imaging.EncoderParameters]::new(1)
try {
 $opts.Param[0]=[Drawing.Imaging.EncoderParameter]::new([Drawing.Imaging.Encoder]::Quality,[long]93)
 $jpeg=[Drawing.Imaging.ImageCodecInfo]::GetImageEncoders() | Where-Object MimeType -eq 'image/jpeg'
 $img.Save($photo,$jpeg,$opts)
} finally {$opts.Dispose(); $img.Dispose()}
$refs='WindowsBase','PresentationCore','PresentationFramework' | ForEach-Object {"/reference:$framework\WPF\$_.dll"}
& "$framework\csc.exe" /nologo /target:winexe /platform:x64 /optimize+ /codepage:65001 @refs `
 /reference:System.Xaml.dll /reference:System.Windows.Forms.dll "/out:$Destination" "/win32icon:$source\nefkon.ico" `
 "/resource:$source\Setup.xaml,layout" "/resource:$PSScriptRoot\..\..\assets\icons\nefkon.png,mark" "/resource:$photo,summit" `
 "/resource:$Engine,package" $metadata "$source\Setup.cs"
if($LASTEXITCODE -or !(Test-Path -LiteralPath $Destination)){throw 'WPF installer build failed'}
