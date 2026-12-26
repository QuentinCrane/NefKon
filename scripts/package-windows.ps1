#Requires -Version 7.2
[CmdletBinding()]
param([string]$MakeNSIS='makensis.exe',[string]$OutputDirectory=(Join-Path $PSScriptRoot '..\artifacts\windows\local'))
& "$PSScriptRoot\windows\package-windows.ps1" @PSBoundParameters
