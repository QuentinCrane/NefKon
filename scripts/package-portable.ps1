#Requires -Version 7.2
[CmdletBinding()]
param([string]$Destination=(Join-Path ([System.IO.Path]::GetTempPath()) ('NefKon-portable-'+[guid]::NewGuid().ToString('N'))),[string]$ExePath='', [string]$LabPath='')
& "$PSScriptRoot\windows\package-portable.ps1" @PSBoundParameters
