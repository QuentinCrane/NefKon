# 2560x1400 NX reference includes 29 px title bar. Candidate is a 2560x1371 client capture.
# Row 0 measures the card edges. Rows 1-6 measure visible text bounds. Deltas are candidate minus reference.
[CmdletBinding()]
param([Parameter(Mandatory=$true)][string]$Reference,[Parameter(Mandatory=$true)][string]$Candidate)
$ErrorActionPreference='Stop'
Add-Type -AssemblyName System.Drawing
function Measure-Card($path,$offset) {
    $b=[Drawing.Bitmap]::new((Resolve-Path -LiteralPath $path).Path)
    try {
        if($b.Width -ne 2560 -or $b.Height -ne 1371+$offset){throw "Unexpected size $($b.Size)"}
        $box=@{}
        foreach($edge in 'left','right','top','bottom'){
            $found=$false
            $range=switch($edge){'left'{824..890} 'right'{1215..1120} 'top'{183..228} 'bottom'{480..402}}
            foreach($i in $range){
                $p=if($edge -in 'left','right'){$b.GetPixel($i,(275+$offset))}else{$b.GetPixel(850,($i+$offset))}
                if($p.R -ge 18 -and $p.R -le 38 -and $p.R -eq $p.B -and $p.R -eq $p.G){
                    $box[$edge]=$i
                    $found=$true
                    break
                }
            }
            if(!$found){throw "Missing $edge"}
        }
        $rows=@()
        foreach($y in ($box.top+4)..($box.bottom-4)){
            $left=9999;$right=0
            foreach($x in ($box.left+4)..($box.right-4)){
                if($b.GetPixel($x,($y+$offset)).G -ge 115){
                    if($x -lt $left){$left=$x}
                    $right=$x
                }
            }
            if($right -gt 0){
                if(!$rows.Count -or ($y-$rows[-1].bottom) -gt 4){
                    $rows+=@{top=$y;bottom=$y;left=$left;right=$right}
                }else{
                    $row=$rows[-1]
                    $row.bottom=$y
                    $row.left=[Math]::Min($row.left,$left)
                    $row.right=[Math]::Max($row.right,$right)
                }
            }
        }
        if($rows.Count -ne 6){throw "Expected six visible rows, found $($rows.Count)"}
        @($box)+$rows
    }finally{$b.Dispose()}
}
$a=Measure-Card $Reference 29
$b=Measure-Card $Candidate 0
foreach($i in 0..6){
    $row=[ordered]@{Row=$i}
    foreach($edge in 'left','top','right','bottom'){
        $row[$edge]=$a[$i][$edge]
        $row["d$edge"]=$b[$i][$edge]-$a[$i][$edge]
    }
    [pscustomobject]$row
}
