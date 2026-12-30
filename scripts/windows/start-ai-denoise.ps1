# Launch NefKon with the locally provisioned RawNIND runtime. No network access.
param([Parameter(Mandatory=$true)][string]$Python,[Parameter(Mandatory=$true)][string]$Model,[string]$Dependencies,[string]$Exe=(Join-Path $PSScriptRoot '../../target/release/nefkon.exe'),[switch]$Cpu)
$ErrorActionPreference='Stop'
$env:NEFKON_AI_PYTHON=(Resolve-Path -LiteralPath $Python).Path
$env:NEFKON_AI_MODEL=(Resolve-Path -LiteralPath $Model).Path
$hash=(Get-FileHash -LiteralPath $env:NEFKON_AI_MODEL -Algorithm SHA256).Hash.ToLowerInvariant()
if($hash -ne '5111f19a66a9377002e2ff4ca87de8e3303085b33e6dc11746e42ce811bf6cc1'){throw 'Unexpected RawNIND model digest'}
if($Dependencies){$deps=(Resolve-Path -LiteralPath $Dependencies).Path;$env:PYTHONPATH=$deps;$env:PATH=(Join-Path $deps 'nvidia/cudnn/bin')+';'+$env:PATH}
if($Cpu){$env:NEFKON_AI_CPU='1'}else{[Environment]::SetEnvironmentVariable('NEFKON_AI_CPU',$null,'Process')}
& $env:NEFKON_AI_PYTHON -c "import numpy, onnxruntime; print(onnxruntime.get_available_providers())"
if($LASTEXITCODE){throw 'AI runtime import failed'}
& (Resolve-Path -LiteralPath $Exe).Path
