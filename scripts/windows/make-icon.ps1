# Draw the application mark at each icon size, with a 4x supersampling pass.
Add-Type -AssemblyName System.Drawing
$root=Join-Path $PSScriptRoot '..\..\packaging\windows'
$markPath=Join-Path $PSScriptRoot '..\..\assets\icons\nefkon.png'
$images=@()
$sizes=16,20,24,32,40,48,64,128,256
foreach($size in $sizes){
 $b=[Drawing.Bitmap]::new($size*4,$size*4)
 $g=[Drawing.Graphics]::FromImage($b)
 $g.SmoothingMode='AntiAlias'
 $g.ScaleTransform($size/64,$size/64)
 $shape=[Drawing.Drawing2D.GraphicsPath]::new()
 foreach($corner in @(@(4,4,180),@(152,4,270),@(152,152,0),@(4,152,90))){
   $shape.AddArc($corner[0],$corner[1],100,100,$corner[2],90)
 }
 $shape.CloseFigure()
 $bg=[Drawing.SolidBrush]::new([Drawing.Color]::FromArgb(4,35,31))
 $gold=[Drawing.SolidBrush]::new([Drawing.Color]::FromArgb(255,230,18))
 $g.FillPath($bg,$shape)
 $g.FillRectangle($gold,56,43,144,18)
 $points=[Drawing.Point[]]@('56,210','56,79','90,79','166,159','166,79','200,79','200,210','167,210','90,129','90,210')
 $g.FillPolygon([Drawing.Brushes]::White,$points)
 $g.Dispose();$bg.Dispose();$gold.Dispose();$shape.Dispose()
 $icon=[Drawing.Bitmap]::new($size,$size)
 $g=[Drawing.Graphics]::FromImage($icon)
 $g.InterpolationMode='HighQualityBicubic'
 $g.PixelOffsetMode='Half'
 $g.DrawImage($b,0,0,$size,$size)
 $g.Dispose();$b.Dispose()
 $ms=[IO.MemoryStream]::new()
 $icon.Save($ms,[Drawing.Imaging.ImageFormat]::Png)
 $images+=,($ms.ToArray())
 $ms.Dispose();$icon.Dispose()
}
[IO.File]::WriteAllBytes($markPath,$images[-1])
$writer=[IO.BinaryWriter]::new([IO.File]::Create((Join-Path $root 'nefkon.ico')))
try{
 $writer.Write([uint16]0);$writer.Write([uint16]1);$writer.Write([uint16]$sizes.Count)
 $offset=6+16*$sizes.Count
 for($i=0;$i -lt $sizes.Count;$i++){
  $side=[byte]($sizes[$i]%256)
  $writer.Write($side);$writer.Write($side);$writer.Write([uint16]0)
  $writer.Write([uint16]1);$writer.Write([uint16]32)
  $writer.Write([int]$images[$i].Length);$writer.Write([int]$offset)
  $offset+=$images[$i].Length
 }
 foreach($bytes in $images){$writer.Write([byte[]]$bytes)}
}finally{$writer.Dispose()}
# Installer artwork uses the same mark as the app.
$banner=[Drawing.Bitmap]::new(164,314,[Drawing.Imaging.PixelFormat]::Format24bppRgb)
$canvas=[Drawing.Graphics]::FromImage($banner)
$canvas.Clear([Drawing.Color]::FromArgb(4,35,31))
$mark=[Drawing.Image]::FromFile($markPath)
$canvas.DrawImage($mark,20,55,124,124)
$canvas.TextRenderingHint='AntiAliasGridFit'
$font=[Drawing.Font]::new('Segoe UI',20,[Drawing.FontStyle]::Bold)
$canvas.DrawString('NefKon',$font,[Drawing.Brushes]::White,15,180)
$canvas.FillRectangle([Drawing.Brushes]::Gold,24,286,34,4)
$banner.Save((Join-Path $root 'wizard.bmp'),[Drawing.Imaging.ImageFormat]::Bmp)
$font.Dispose();$canvas.Dispose();$mark.Dispose();$banner.Dispose()
