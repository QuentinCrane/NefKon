# Measure selected UI landmarks only. Does not score the photographic raster.
[CmdletBinding(DefaultParameterSetName='Image')]
param(
    [Parameter(Mandatory=$true,ParameterSetName='Image')][string]$Reference,
    [Parameter(Mandatory=$true,ParameterSetName='Recorded')][switch]$RecordedBaseline,
    [Parameter(Mandatory=$true)][string]$Candidate,
    [switch]$Strict
)
$ErrorActionPreference='Stop'
Add-Type -AssemblyName System.Drawing
function Measure-Landmarks([string]$Path,[int]$Title){
    $b=[Drawing.Bitmap]::new((Resolve-Path -LiteralPath $Path).Path)
    try {
        if($b.Width -ne 2048 -or ($b.Height-$Title) -ne 1097){throw "Expected 2048x1097 client pixels for $Path"}
        function Find-Edge([string]$Axis,[int]$Fixed,[int]$Start,[int]$End,[string]$Color){
            $step=if($End -ge $Start){1}else{-1}
            for($i=$Start;$i -ne ($End+$step);$i+=$step){
                $p=if($Axis -eq 'x'){$b.GetPixel($i,($Fixed+$Title))}else{$b.GetPixel($Fixed,($i+$Title))}
                $found=switch ($Color){
                    'white' {$p.R -ge 220 -and $p.G -ge 220 -and $p.B -ge 220}
                    # Accept the original yellow and amber with 1 level of render rounding.
                    'accent' {
                        ($p.R -gt 220 -and $p.G -gt 200 -and $p.B -lt 60) -or
                        ([Math]::Abs($p.R - 243) -le 1 -and [Math]::Abs($p.G - 161) -le 1 -and [Math]::Abs($p.B - 80) -le 1) -or
                        ([Math]::Abs($p.R - 255) -le 1 -and [Math]::Abs($p.G - 139) -le 1 -and [Math]::Abs($p.B - 60) -le 1)
                    }
                    'black' {$p.R -lt 10 -and $p.G -lt 10 -and $p.B -lt 10}
                    'card' {$p.R -ge 18 -and $p.R -le 38 -and $p.G -eq $p.R -and $p.B -eq $p.R}
                }
                if($found){return $i}
            }
            throw "Landmark missing in $Path at $Axis $Fixed ($Start to $End, $Color)"
        }
        [ordered]@{
            'single icon left' = Find-Edge x 120 425 505 accent
            'single icon right' = Find-Edge x 120 510 440 accent
            'film outline left' = Find-Edge x 275 350 435 white
            'film outline right' = Find-Edge x 275 640 570 white
            'film outline top' = Find-Edge y 405 149 200 white
            'film outline bottom' = Find-Edge y 405 425 365 white
            'photo info left' = Find-Edge x 163 657 700 card
            'photo info right' = Find-Edge x 163 985 914 card
            'photo info top' = Find-Edge y 711 150 177 card
            'photo info bottom' = Find-Edge y 711 380 337 card
            'canvas bottom' = Find-Edge y 800 1069 1020 black
            'rating group left' = Find-Edge x 1064 822 915 card
            'rating group right' = Find-Edge x 1064 1225 1135 card
        }
    }finally{$b.Dispose()}
}
# Historical NX Studio 1.11.0 client coordinates in docs/WORKSPACES.md.
# A supplied original is always measured directly, with its title bar excluded.
$target=if($RecordedBaseline){
    [ordered]@{
        'single icon left'=472; 'single icon right'=492
        'film outline left'=384; 'film outline right'=611
        'film outline top'=171; 'film outline bottom'=398
        'photo info left'=665; 'photo info right'=947
        'photo info top'=155; 'photo info bottom'=352
        'canvas bottom'=1048
        'rating group left'=865; 'rating group right'=1189
    }
}else{ Measure-Landmarks $Reference 23 }
$current=Measure-Landmarks $Candidate 0
$mismatch=0
foreach($name in $target.Keys){
    if($current[$name] -ne $target[$name]){$mismatch++}
    [pscustomobject]@{Landmark=$name;Reference=$target[$name];Candidate=$current[$name];Delta=$current[$name]-$target[$name]}
}
if($Strict -and $mismatch){throw "$mismatch workspace landmarks differ. Compare matching photo, zoom and UI scale."}
