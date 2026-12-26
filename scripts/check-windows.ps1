#Requires -Version 7.2
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Setup,[string]$PreviousSetup,[string]$CompareBuild=(Join-Path $PSScriptRoot '..\target\release'))
& "$PSScriptRoot\windows\check-windows.ps1" @PSBoundParameters
