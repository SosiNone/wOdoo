$ErrorActionPreference = 'Stop'
. "$PSScriptRoot/release.ps1"

function Assert([bool]$Condition, [string]$Message) {
    if (!$Condition) { throw $Message }
}

function Expect-Failure([scriptblock]$Operation, [string]$Pattern) {
    $failure = $null
    try { & $Operation } catch { $failure = $_.Exception.Message }
    Assert ($null -ne $failure -and $failure -like $Pattern) "Expected failure '$Pattern'; got '$failure'"
}

function New-FakeExecutable([uint16]$Machine = 0x8664) {
    $binary = [byte[]]::new(128)
    $binary[0] = 0x4d; $binary[1] = 0x5a; $binary[60] = 64
    $binary[64] = 0x50; $binary[65] = 0x45
    $binary[68] = $Machine -band 0xff; $binary[69] = $Machine -shr 8
    return , $binary
}

function New-Zip([string]$Path, [hashtable]$Entries) {
    if (Test-Path -LiteralPath $Path) { Remove-Item -LiteralPath $Path }
    $zip = [IO.Compression.ZipFile]::Open($Path, [IO.Compression.ZipArchiveMode]::Create)
    try {
        foreach ($name in $Entries.Keys) {
            $stream = $zip.CreateEntry($name).Open()
            try { $stream.Write($Entries[$name], 0, $Entries[$name].Length) } finally { $stream.Dispose() }
        }
    } finally { $zip.Dispose() }
}

# A fake wodoo.exe with the license texts built in, as release builds have them.
function New-FakeApp([byte[]]$License, [byte[]]$Notices, [uint16]$Machine = 0x8664) {
    return , [byte[]]((New-FakeExecutable $Machine) + $License + $Notices)
}

# Writes what `vpk pack` would produce for $Version, with a fake exe inside,
# and the staged exe that becomes the portable download.
function New-FakePackOutput([string]$Directory, [string]$Executable, [string]$Version, [hashtable]$AppFiles) {
    $null = New-Item -ItemType Directory -Force -Path $Directory, (Split-Path -Parent $Executable)
    $package = Join-Path $Directory "wOdooApp-$Version-full.nupkg"
    $entries = @{}
    foreach ($name in $AppFiles.Keys) { $entries["lib/app/$name"] = $AppFiles[$name] }
    New-Zip $package $entries
    if ($AppFiles.ContainsKey('wodoo.exe')) { [IO.File]::WriteAllBytes($Executable, $AppFiles['wodoo.exe']) }
    [IO.File]::WriteAllBytes((Join-Path $Directory 'wOdooApp-win-Setup.exe'), (New-FakeExecutable))
    $feed = @{ Assets = @(@{
        PackageId = 'wOdooApp'; Version = $Version; Type = 'Full'; FileName = "wOdooApp-$Version-full.nupkg"
        SHA256 = (Get-FileHash -Algorithm SHA256 -LiteralPath $package).Hash; Size = (Get-Item -LiteralPath $package).Length
    }) }
    [IO.File]::WriteAllText((Join-Path $Directory 'releases.win.json'), ($feed | ConvertTo-Json -Depth 4))
    [IO.File]::WriteAllText((Join-Path $Directory 'RELEASES'), 'not shipped')
}

$repoRoot = Split-Path $PSScriptRoot -Parent
$fixture = Join-Path $repoRoot "target/release-tests-$([guid]::NewGuid().ToString('N'))"
$null = New-Item -ItemType Directory -Path "$fixture/src" -Force
Push-Location $fixture
try {
    [IO.File]::WriteAllText("$fixture/Cargo.toml", "[package]`nname = `"wodoo`"`nversion = `"1.2.3`"`nedition = `"2024`"`n")
    [IO.File]::WriteAllText("$fixture/src/main.rs", 'fn main() {}')
    [IO.File]::WriteAllText("$fixture/.gitignore", "/target`n")
    $changelog = "# Changelog`n`n## 1.2.3 - 2026-10-23`n`n- A fixture release.`n`n## 1.2.2 - 2026-10-22`n`n- Older notes.`n"
    [IO.File]::WriteAllText("$fixture/CHANGELOG.md", $changelog)
    $null = Invoke-Checked cargo @('generate-lockfile', '--offline')
    $null = Invoke-Checked git @('init', '--quiet')
    $null = Invoke-Checked git @('config', 'user.name', 'Release tests')
    $null = Invoke-Checked git @('config', 'user.email', 'release-tests@example.invalid')
    $null = Invoke-Checked git @('config', 'core.autocrlf', 'false')
    $null = Invoke-Checked git @('config', 'commit.gpgsign', 'false')
    $null = Invoke-Checked git @('config', 'tag.gpgsign', 'false')
    $null = Invoke-Checked git @('add', '.')
    $null = Invoke-Checked git @('commit', '--quiet', '-m', 'Fixture release')
    $null = Invoke-Checked git @('update-ref', 'refs/remotes/origin/main', 'HEAD')
    $null = Invoke-Checked git @('tag', '-a', 'v1.2.3', '-m', 'Release v1.2.3')

    # Version, tag and changelog validation.
    $info = Get-ReleaseInfo 'v1.2.3' -CheckMain
    Assert ($info.Section -eq '- A fixture release.') 'Notes must exclude adjacent sections'
    Assert ($info.Notes.StartsWith("- A fixture release.`n`n---`n")) 'Release notes must start with the changelog section'
    Assert ($info.Notes.Contains('not affiliated with or endorsed by Odoo S.A.')) 'Release notes must carry the disclaimer'
    Assert ($info.Notes.Contains('**wOdoo.exe**') -and $info.Notes.Contains('**wOdoo-Setup.exe**')) 'Release notes must say which file to download'
    Assert (!$info.Prerelease) 'Stable version classified as prerelease'
    Expect-Failure { Get-ReleaseInfo 'v9.0.0' } '*must match package version*'
    Assert ((Get-ReleaseInfo -AllowPreview).Section -eq '- A fixture release.') 'A preview must use an existing changelog section'
    [IO.File]::WriteAllText("$fixture/CHANGELOG.md", "# Changelog`n`n## 1.2.2 - 2026-10-22`n`n- Older notes.`n")
    Expect-Failure { Get-ReleaseInfo 'v1.2.3' } '*dated changelog*'
    Assert ((Get-ReleaseInfo -AllowPreview).Section -eq 'Preview build of 1.2.3. Not a release.') 'A preview without a changelog section needs placeholder notes'
    [IO.File]::WriteAllText("$fixture/CHANGELOG.md", $changelog.Replace('## 1.2.3 - 2026-10-23', '## 1.2.3'))
    Expect-Failure { Get-ReleaseInfo 'v1.2.3' } '*dated changelog*'
    Expect-Failure { Get-ReleaseInfo -AllowPreview } '*dated changelog*'
    [IO.File]::WriteAllText("$fixture/CHANGELOG.md", $changelog.Replace('2026-10-23', '2026-02-30'))
    Expect-Failure { Get-ReleaseInfo 'v1.2.3' } '*ParseExact*'
    [IO.File]::WriteAllText("$fixture/CHANGELOG.md", $changelog + "`n## 1.2.3 - 2026-10-23`n`n- Duplicate.`n")
    Expect-Failure { Get-ReleaseInfo 'v1.2.3' } '*dated changelog*'
    [IO.File]::WriteAllText("$fixture/CHANGELOG.md", $changelog.Replace('- A fixture release.', ''))
    Expect-Failure { Get-ReleaseInfo 'v1.2.3' } '*nonempty dated changelog*'
    [IO.File]::WriteAllText("$fixture/CHANGELOG.md", $changelog)
    $null = Invoke-Checked git @('tag', '-d', 'v1.2.3')
    $null = Invoke-Checked git @('tag', 'v1.2.3')
    Expect-Failure { Get-ReleaseInfo 'v1.2.3' -CheckMain } '*annotated*'
    $null = Invoke-Checked git @('tag', '-d', 'v1.2.3')
    $null = Invoke-Checked git @('tag', '-a', 'v1.2.3', '-m', 'Release v1.2.3')
    $null = Invoke-Checked git @('update-ref', '-d', 'refs/remotes/origin/main')
    Expect-Failure { Get-ReleaseInfo 'v1.2.3' -CheckMain } '*git failed*'
    $null = Invoke-Checked git @('update-ref', 'refs/remotes/origin/main', 'HEAD')

    # Asset naming, checksums and package checks, with Velopack's output faked.
    Assert ((Get-ExpectedAssets '1.2.3') -join '|' -ceq 'releases.win.json|SHA256SUMS.txt|wOdoo-Setup.exe|wOdoo.exe|wOdooApp-1.2.3-full.nupkg') 'Unexpected asset names'
    function Get-ExecutableVersion { param([string]$Path) '1.2.3' }
    $license = [Text.Encoding]::UTF8.GetBytes('MIT fixture')
    $notices = [Text.Encoding]::UTF8.GetBytes('<p>notices</p>')
    $appFiles = @{
        'wodoo.exe' = (New-FakeApp $license $notices)
        'LICENSE.txt' = $license
        'THIRD-PARTY-NOTICES.html' = $notices
    }
    $packOutput = Join-Path $fixture 'target/velopack/out'
    $executable = Join-Path $fixture 'target/velopack/pack/wodoo.exe'
    $assets = Join-Path $fixture 'target/release-assets'
    New-FakePackOutput $packOutput $executable '1.2.3' $appFiles
    Copy-ReleaseAssets $info $packOutput $executable $assets
    Test-ReleasePackage $info $assets
    Assert ((Get-FileSha256 (Join-Path $assets 'wOdoo.exe')) -ceq (Get-FileSha256 $executable)) 'The portable download is the packed exe'
    Assert (!(Test-Path (Join-Path $assets 'RELEASES'))) 'Only the expected vpk outputs are released'

    function Get-ExecutableVersion { param([string]$Path) '1.2.2' }
    Expect-Failure { Test-ReleasePackage $info $assets } '*reports version 1.2.2*'
    function Get-ExecutableVersion { param([string]$Path) '1.2.3' }

    [IO.File]::WriteAllText((Join-Path $assets 'extra.txt'), 'stray')
    Expect-Failure { Test-ReleasePackage $info $assets } '*Unexpected release assets*'
    Remove-Item (Join-Path $assets 'extra.txt')

    $setup = Join-Path $assets 'wOdoo-Setup.exe'
    $setupBytes = [IO.File]::ReadAllBytes($setup)
    [IO.File]::WriteAllBytes($setup, $setupBytes + [byte]0)
    Expect-Failure { Test-ReleasePackage $info $assets } '*Checksum does not match for wOdoo-Setup.exe*'
    [IO.File]::WriteAllBytes($setup, $setupBytes)
    Test-ReleasePackage $info $assets

    $feedPath = Join-Path $assets 'releases.win.json'
    $feedText = Get-Content -Raw -LiteralPath $feedPath
    $feed = $feedText | ConvertFrom-Json
    $feed.Assets[0].Size = 1
    [IO.File]::WriteAllText($feedPath, ($feed | ConvertTo-Json -Depth 4))
    Copy-ReleaseAssets $info $packOutput $executable $assets
    [IO.File]::WriteAllText($feedPath, ($feed | ConvertTo-Json -Depth 4))
    $sums = (Get-Content -Raw -LiteralPath (Join-Path $assets 'SHA256SUMS.txt')) -replace '[0-9a-f]{64}(?=  releases\.win\.json)', (Get-FileSha256 $feedPath)
    [IO.File]::WriteAllText((Join-Path $assets 'SHA256SUMS.txt'), $sums)
    Expect-Failure { Test-ReleasePackage $info $assets } '*releases.win.json does not match*'

    # The portable download must be the exe inside the update package.
    New-FakePackOutput $packOutput $executable '1.2.3' $appFiles
    [IO.File]::WriteAllBytes($executable, (New-FakeApp $license ([Text.Encoding]::UTF8.GetBytes('<p>other</p>'))))
    Copy-ReleaseAssets $info $packOutput $executable $assets
    Expect-Failure { Test-ReleasePackage $info $assets } '*wOdoo.exe must be the packaged wodoo.exe*'

    # Settings → About opens the texts built into the exe: they must match the shipped files.
    $appFiles['wodoo.exe'] = (New-FakeApp $license ([Text.Encoding]::UTF8.GetBytes('<p>stub</p>')))
    New-FakePackOutput $packOutput $executable '1.2.3' $appFiles
    Copy-ReleaseAssets $info $packOutput $executable $assets
    Expect-Failure { Test-ReleasePackage $info $assets } '*packaged THIRD-PARTY-NOTICES.html built in*'
    $appFiles['wodoo.exe'] = (New-FakeApp $license $notices)

    $appFiles.Remove('THIRD-PARTY-NOTICES.html')
    New-FakePackOutput $packOutput $executable '1.2.3' $appFiles
    Copy-ReleaseAssets $info $packOutput $executable $assets
    Expect-Failure { Test-ReleasePackage $info $assets } '*nonempty THIRD-PARTY-NOTICES.html*'

    $appFiles['THIRD-PARTY-NOTICES.html'] = $notices
    $appFiles['wodoo.exe'] = (New-FakeApp $license $notices 0x014c)
    New-FakePackOutput $packOutput $executable '1.2.3' $appFiles
    Copy-ReleaseAssets $info $packOutput $executable $assets
    Expect-Failure { Test-ReleasePackage $info $assets } '*Windows x64*'

    Remove-Item -LiteralPath (Join-Path $packOutput 'wOdooApp-win-Setup.exe')
    Expect-Failure { Copy-ReleaseAssets $info $packOutput $executable $assets } '*did not produce wOdooApp-win-Setup.exe*'
    New-FakePackOutput $packOutput $executable '1.2.3' $appFiles
    Remove-Item -LiteralPath $executable
    Expect-Failure { Copy-ReleaseAssets $info $packOutput $executable $assets } '*Missing packed executable*'

    Write-Host 'Release tooling checks passed.'
} finally {
    Pop-Location
    Remove-Item -Recurse -Force -LiteralPath $fixture -ErrorAction SilentlyContinue
}
