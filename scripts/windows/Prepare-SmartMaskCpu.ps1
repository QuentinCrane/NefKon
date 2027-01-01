# Generate the optional, exact Windows CPU DETR graph from your own model.
[CmdletBinding()]
param(
    [Parameter(Mandatory=$true)][string]$Python,
    [string]$Model = (Join-Path $env:LOCALAPPDATA 'NefKonAI\smart-mask\detr-panoptic.onnx'),
    [string]$Wheel
)
$ErrorActionPreference='Stop'
$Model=(Resolve-Path -LiteralPath $Model).Path
$base=(Get-Item -LiteralPath $Model)
if ($base.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw 'The model must be an ordinary local file.' }
if ($base.Length -ne 172282717 -or (Get-FileHash -LiteralPath $Model).Hash -ne 'f41a80cd659d1ae2e4981f2423955d983d28657d747e965ddc980b7768042de1') { throw 'The original DETR model does not match the supported hash.' }
$output=Join-Path $base.DirectoryName 'detr-selected.onnx'
if (Test-Path -LiteralPath $output) {
    $existing=Get-Item -LiteralPath $output
    if (($existing.Attributes -band [IO.FileAttributes]::ReparsePoint) -or $existing.Length -ne 172283417 -or (Get-FileHash -LiteralPath $output).Hash -ne '50400e26ea62ccd94c4bf363813db3010f2b61ec7d44cfaaa2cda4ca2f9908ab') { throw 'An existing optimized model is invalid. No files were replaced.' }
    Write-Output "Already verified: $output"
    return
}
$prepare=Join-Path $PSScriptRoot 'prepare_detr.py'
if (!(Test-Path -LiteralPath $prepare)) { $prepare=Join-Path $PSScriptRoot '..\macos\prepare_detr.py' }
$prepare=(Resolve-Path -LiteralPath $prepare).Path
$version=& $Python -c "import sys,platform,numpy,google.protobuf; assert platform.machine().lower() in ('amd64','x86_64'); print(f'{sys.version_info.major}{sys.version_info.minor}')"
if ($LASTEXITCODE -ne 0) { throw 'Use the configured 64-bit Python with NumPy and protobuf.' }
$hashes=@{
    '311'='a5810194f0f6be2e58c8d6dedc6119510df7a14280dd07ed5f0f0a85bd74816a';
    '312'='102c04edc76b16e9dfeda5a64c1fccd7d3d2913b1544750c01d38f1ac3c04e05';
    '313'='230b0fb615e5b798dc4a3718999ec1828360bc71274abd14f915135eab0255f1'
}
$expected=$hashes[$version]
if (!$expected) { throw 'Use CPython 3.11, 3.12 or 3.13 x64.' }
$filename="onnx-1.18.0-cp$version-cp$version-win_amd64.whl"
$parent=[IO.Path]::GetTempPath()
$work=Join-Path $parent ("nefkon-detr-builder-"+[guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $work|Out-Null
$oldPath=$env:PYTHONPATH
$oldBytecode=$env:PYTHONDONTWRITEBYTECODE
try {
    if (!$Wheel) {
        $requirements=Join-Path $work 'requirements.txt'
        Set-Content -LiteralPath $requirements -Encoding ascii -Value "onnx==1.18.0 --hash=sha256:$expected"
        & $Python -m pip --isolated download --index-url https://pypi.org/simple --no-deps --only-binary=:all: --require-hashes --dest $work -r $requirements
        if ($LASTEXITCODE -ne 0) { throw 'Verified ONNX tooling download failed.' }
        $Wheel=Join-Path $work $filename
    }
    $Wheel=(Resolve-Path -LiteralPath $Wheel).Path
    if ((Split-Path $Wheel -Leaf) -ne $filename -or (Get-FileHash -LiteralPath $Wheel).Hash -ne $expected) { throw 'Unexpected ONNX tooling wheel.' }
    $deps=Join-Path $work 'deps'
    & $Python -m pip --isolated install --no-index --no-deps --target $deps $Wheel
    if ($LASTEXITCODE -ne 0) { throw 'Temporary ONNX tooling installation failed.' }
    $env:PYTHONPATH=if ($oldPath) { "$deps;$oldPath" } else { $deps }
    $env:PYTHONDONTWRITEBYTECODE='1'
    & $Python $prepare $Model
    if ($LASTEXITCODE -ne 0) { throw 'The original model remains usable; optimized graph was not prepared.' }
    if ((Get-Item -LiteralPath $output).Length -ne 172283417 -or (Get-FileHash -LiteralPath $output).Hash -ne '50400e26ea62ccd94c4bf363813db3010f2b61ec7d44cfaaa2cda4ca2f9908ab') { throw 'Unexpected optimized model.' }
    Write-Output "Verified: $output (164.3 MiB). Restart NefKon to use it for CPU smart masks; CUDA continues using the original."
} finally {
    $env:PYTHONPATH=$oldPath
    $env:PYTHONDONTWRITEBYTECODE=$oldBytecode
    if ((Resolve-Path -LiteralPath $work).Path -eq [IO.Path]::GetFullPath($work) -and (Split-Path $work -Leaf) -like 'nefkon-detr-builder-*') {
        Remove-Item -LiteralPath $work -Recurse -Force
    }
}
