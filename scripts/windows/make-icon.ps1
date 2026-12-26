#Requires -Version 7.2
$ErrorActionPreference = "Stop"
& node (Join-Path $PSScriptRoot "..\common\make-icons.mjs")
if ($LASTEXITCODE) { throw "Icon generation failed" }
