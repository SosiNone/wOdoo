[CmdletBinding()]
param([string]$Output = 'target/licenses/THIRD-PARTY-NOTICES.html')

# Builds the third-party notices that ship next to wodoo.exe: cargo-about lists
# every Rust crate with its license text (about.toml, about.hbs), then the
# embedded fonts' OFL texts are added from assets/fonts.
$ErrorActionPreference = 'Stop'

$fonts = @(
    @{ Name = 'IBM Plex Sans (Regular, SemiBold)'; Source = 'https://github.com/IBM/plex'; License = 'assets/fonts/ibm-plex-sans/license.txt' }
    @{ Name = 'Lilex (Regular)'; Source = 'https://github.com/mishamyrt/Lilex'; License = 'assets/fonts/lilex/OFL.txt' }
)

$directory = Split-Path -Parent $Output
if ($directory) { $null = New-Item -ItemType Directory -Force -Path $directory }
$raw = "$Output.crates"
# --fail stops on a crate whose license is unknown or not accepted in about.toml.
& cargo about generate --locked --fail --output-file $raw about.hbs
if ($LASTEXITCODE -ne 0) { throw "cargo about failed (exit $LASTEXITCODE). Is cargo-about installed? See docs/development.md." }

$sections = foreach ($font in $fonts) {
    $text = [Net.WebUtility]::HtmlEncode((Get-Content -Raw -LiteralPath $font.License).Trim())
    "<h3>$($font.Name)</h3>`n<p class=`"muted`">Source: <a href=`"$($font.Source)`">$($font.Source)</a></p>`n<pre>$text</pre>"
}
$page = Get-Content -Raw -LiteralPath $raw
$placeholder = '<!-- FONT-LICENSES -->'
if (!$page.Contains($placeholder)) { throw "about.hbs is missing the $placeholder placeholder" }
[IO.File]::WriteAllText($Output, $page.Replace($placeholder, ($sections -join "`n")))
Remove-Item -LiteralPath $raw
Write-Host "Wrote $Output"
