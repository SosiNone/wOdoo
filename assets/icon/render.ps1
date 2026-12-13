# Renders wodoo.svg and wodoo-small.svg into wodoo.ico with headless Microsoft Edge.
# Run it after changing either SVG: powershell -File assets/icon/render.ps1
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing

$here = $PSScriptRoot
# wodoo-small.svg is drawn on a 16 px grid for the sizes where a hairline would blur.
$sizes = @(
    @{ Size = 16; Svg = 'wodoo-small.svg' }
    @{ Size = 20; Svg = 'wodoo-small.svg' }
    @{ Size = 24; Svg = 'wodoo-small.svg' }
    @{ Size = 32; Svg = 'wodoo.svg' }
    @{ Size = 40; Svg = 'wodoo.svg' }
    @{ Size = 48; Svg = 'wodoo.svg' }
    @{ Size = 64; Svg = 'wodoo.svg' }
    @{ Size = 96; Svg = 'wodoo.svg' }
    @{ Size = 128; Svg = 'wodoo.svg' }
    @{ Size = 256; Svg = 'wodoo.svg' }
)

$edge = @(
    "${env:ProgramFiles(x86)}\Microsoft\Edge\Application\msedge.exe"
    "$env:ProgramFiles\Microsoft\Edge\Application\msedge.exe"
) | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $edge) { throw 'Microsoft Edge was not found.' }

$work = Join-Path ([IO.Path]::GetTempPath()) ("wodoo-icon-" + [Guid]::NewGuid())
New-Item -ItemType Directory $work | Out-Null
try {
    Copy-Item (Join-Path $here 'wodoo.svg'), (Join-Path $here 'wodoo-small.svg') $work

    # Lay every size out side by side on one transparent page, then crop them apart.
    $x = 0
    $images = foreach ($entry in $sizes) {
        $entry.X = $x
        "<img src=""$($entry.Svg)"" style=""position:absolute;left:${x}px;top:0;width:$($entry.Size)px;height:$($entry.Size)px"">"
        $x += $entry.Size + 8
    }
    $html = "<!DOCTYPE html><html><body style=""margin:0;background:transparent"">$($images -join '')</body></html>"
    Set-Content (Join-Path $work 'sheet.html') $html -Encoding UTF8

    $shot = Join-Path $work 'sheet.png'
    $url = ([Uri](Join-Path $work 'sheet.html')).AbsoluteUri
    $arguments = @(
        '--headless=new', '--disable-gpu', '--hide-scrollbars', '--force-device-scale-factor=1',
        '--default-background-color=00000000', "--user-data-dir=`"$work\profile`"",
        "--window-size=$x,256", "--screenshot=`"$shot`"", $url
    )
    Start-Process $edge -ArgumentList $arguments -Wait -WindowStyle Hidden
    if (-not (Test-Path $shot)) { throw 'Edge did not write a screenshot.' }

    $sheet = [Drawing.Bitmap]::FromFile($shot)
    $pngs = foreach ($entry in $sizes) {
        $crop = $sheet.Clone(
            [Drawing.Rectangle]::new($entry.X, 0, $entry.Size, $entry.Size),
            [Drawing.Imaging.PixelFormat]::Format32bppArgb)
        $stream = [IO.MemoryStream]::new()
        $crop.Save($stream, [Drawing.Imaging.ImageFormat]::Png)
        $crop.Dispose()
        , $stream.ToArray()
    }
    $sheet.Dispose()

    # ICO with PNG-compressed entries, which Windows reads at every size.
    $out = [IO.MemoryStream]::new()
    $writer = [IO.BinaryWriter]::new($out)
    $writer.Write([UInt16]0)
    $writer.Write([UInt16]1)
    $writer.Write([UInt16]$sizes.Count)
    $offset = 6 + 16 * $sizes.Count
    for ($i = 0; $i -lt $sizes.Count; $i++) {
        $side = [byte]($sizes[$i].Size % 256)
        $writer.Write($side)
        $writer.Write($side)
        $writer.Write([byte]0)
        $writer.Write([byte]0)
        $writer.Write([UInt16]1)
        $writer.Write([UInt16]32)
        $writer.Write([UInt32]$pngs[$i].Length)
        $writer.Write([UInt32]$offset)
        $offset += $pngs[$i].Length
    }
    foreach ($png in $pngs) { $writer.Write($png) }
    $writer.Flush()
    [IO.File]::WriteAllBytes((Join-Path $here 'wodoo.ico'), $out.ToArray())
    Write-Output "Wrote wodoo.ico with $($sizes.Count) sizes."
}
finally {
    Remove-Item $work -Recurse -Force -ErrorAction SilentlyContinue
}
