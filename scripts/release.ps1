[CmdletBinding()]
param(
    [ValidateSet('Validate', 'Package', 'Verify', 'Draft')]
    [string]$Action = 'Validate',
    [string]$Tag,
    [string]$Directory = 'target/release-assets',
    [switch]$RequireMain,
    [switch]$Preview
)

# Release steps for wOdoo. The create-release skill (.claude/skills) runs them
# locally and .github/workflows/release.yml runs them on a version tag:
#   Validate  the tag matches Cargo.toml and CHANGELOG.md has its dated section
#   Package   packs the built exe with Velopack into the release assets
#   Verify    checks the assets: names, checksums, feed and packaged exe version
#   Draft     creates or resumes the GitHub draft release (Actions only)
# -Preview packages the current version before its changelog section exists,
# for the workflow's manual dry run. A preview is never drafted.
$ErrorActionPreference = 'Stop'

$PackId = 'wOdooApp'
$ReleaseFooter = @'
---
**Install:** download **wOdoo-Setup.exe** below and run it. Installed copies update themselves.

**Without installing:** download **wOdoo-Portable.exe** and start it. It is the whole app in one file, but it doesn't update itself.

If Windows SmartScreen warns about an unknown publisher, choose **More info**, then **Run anyway**. You don't need the other files: they are for automatic updates.

wOdoo is an independent project, not affiliated with or endorsed by Odoo S.A. Odoo is a trademark of Odoo S.A.
'@

function Invoke-Checked {
    param([string]$Command, [string[]]$Arguments)
    $output = & $Command @Arguments
    if ($LASTEXITCODE -ne 0) { throw "$Command failed (exit $LASTEXITCODE): $($Arguments -join ' ')" }
    return $output
}

function Get-ChangelogSection {
    param([string]$Changelog, [string]$Version)
    $pattern = '(?ms)^## ' + [regex]::Escape($Version) + ' - (\d{4}-\d{2}-\d{2})\r?\n(.*?)(?=^## |\z)'
    $sections = [regex]::Matches($Changelog, $pattern)
    if ($sections.Count -ne 1 -or [string]::IsNullOrWhiteSpace($sections[0].Groups[2].Value)) {
        throw "Expected one nonempty dated changelog section for $Version"
    }
    $null = [datetime]::ParseExact($sections[0].Groups[1].Value, 'yyyy-MM-dd', [cultureinfo]::InvariantCulture)
    return $sections[0].Groups[2].Value.Trim().Replace("`r`n", "`n")
}

function Get-ReleaseNotes {
    param([string]$Section)
    return "$Section`n`n$($ReleaseFooter.Replace("`r`n", "`n").Trim())"
}

function Get-ReleaseInfo {
    param([string]$ReleaseTag, [switch]$CheckMain, [switch]$AllowPreview)
    $metadata = (Invoke-Checked cargo @('metadata', '--locked', '--no-deps', '--format-version', '1')) | ConvertFrom-Json -AsHashtable
    $package = @($metadata.packages | Where-Object name -EQ 'wodoo')
    if ($package.Count -ne 1) { throw 'Expected exactly one wodoo package' }
    $version = $package[0].version
    if (!$ReleaseTag) { $ReleaseTag = "v$version" }
    if ($ReleaseTag -cne "v$version") {
        throw "Tag $ReleaseTag must match package version v$version"
    }
    $changelog = Get-Content -Raw -LiteralPath 'CHANGELOG.md'
    if ($AllowPreview -and $changelog -notmatch ('(?m)^## ' + [regex]::Escape($version) + '(?=\s|$)')) {
        $section = "Preview build of $version. Not a release."
    } else {
        $section = Get-ChangelogSection $changelog $version
    }
    $commit = (Invoke-Checked git @('rev-parse', 'HEAD')).Trim()
    if ($CheckMain) {
        $tagCommit = (Invoke-Checked git @('rev-parse', "$ReleaseTag^{commit}")).Trim()
        if ($tagCommit -cne $commit) { throw 'Release tag must point to the checked-out commit' }
        if ((Invoke-Checked git @('cat-file', '-t', "refs/tags/$ReleaseTag")) -ne 'tag') {
            throw 'Release tags must be annotated'
        }
        $null = Invoke-Checked git @('merge-base', '--is-ancestor', $commit, 'refs/remotes/origin/main')
    }
    return [pscustomobject]@{
        Tag = $ReleaseTag
        Version = $version
        Commit = $commit
        Prerelease = $version.Split('+')[0].Contains('-')
        Section = $section
        Notes = Get-ReleaseNotes $section
        TargetDirectory = $metadata.target_directory
    }
}

# The Velopack outputs that ship. Setup gets a stable name, so the README can
# link releases/latest/download/wOdoo-Setup.exe. The updater needs the package
# and feed under the names vpk gives them.
function Get-AssetMap {
    param([string]$Version)
    return [ordered]@{
        'wOdoo-Setup.exe' = "$PackId-win-Setup.exe"
        "$PackId-$Version-full.nupkg" = "$PackId-$Version-full.nupkg"
        'releases.win.json' = 'releases.win.json'
    }
}

# The portable download is the packaged wodoo.exe itself, which needs no other
# files. Velopack's portable ZIP is not built.
$PortableAsset = 'wOdoo-Portable.exe'

function Get-ExpectedAssets {
    param([string]$Version)
    return @(@((Get-AssetMap $Version).Keys) + $PortableAsset + 'SHA256SUMS.txt' | Sort-Object)
}

function Get-FileSha256 {
    param([string]$Path)
    return (Get-FileHash -Algorithm SHA256 -LiteralPath $Path).Hash.ToLowerInvariant()
}

function Invoke-VelopackPack {
    param($Info, [string]$PackOutput)
    $binary = Join-Path $Info.TargetDirectory 'release/wodoo.exe'
    $notices = Join-Path $Info.TargetDirectory 'licenses/THIRD-PARTY-NOTICES.html'
    if (!(Test-Path -LiteralPath $binary -PathType Leaf)) { throw 'Build the release executable first (task build-release)' }
    if (!(Test-Path -LiteralPath $notices -PathType Leaf)) { throw 'Generate the third-party notices first (task licenses)' }
    $work = Join-Path $Info.TargetDirectory 'velopack'
    $stage = Join-Path $work 'pack'
    foreach ($path in @($stage, $PackOutput)) {
        if (Test-Path -LiteralPath $path) { Remove-Item -Recurse -Force -LiteralPath $path }
        $null = New-Item -ItemType Directory -Force -Path $path
    }
    # wodoo.exe has the license texts built in for Settings → About. The
    # install folder gets copies too, for anyone who looks there.
    $executable = Join-Path $stage 'wodoo.exe'
    Copy-Item -LiteralPath $binary -Destination $executable
    Copy-Item -LiteralPath 'LICENSE' -Destination (Join-Path $stage 'LICENSE.txt')
    Copy-Item -LiteralPath $notices -Destination (Join-Path $stage 'THIRD-PARTY-NOTICES.html')
    $notes = Join-Path $work 'release-notes.md'
    [IO.File]::WriteAllText($notes, $Info.Section)
    $null = Invoke-Checked dotnet @(
        'vpk', 'pack', '--skip-updates',
        '--packId', $PackId,
        '--packVersion', $Info.Version,
        '--packDir', $stage,
        '--mainExe', 'wodoo.exe',
        '--packTitle', 'wOdoo',
        '--packAuthors', 'Ramon Moscatelli',
        '--icon', 'assets/icon/wodoo.ico',
        '--releaseNotes', $notes,
        '--runtime', 'win-x64',
        '--shortcuts', 'Desktop,StartMenuRoot',
        '--delta', 'None',
        '--noPortable',
        '--outputDir', $PackOutput
    )
    return $executable
}

function Copy-ReleaseAssets {
    param($Info, [string]$PackOutput, [string]$Executable, [string]$OutputDirectory)
    if (Test-Path -LiteralPath $OutputDirectory) { Remove-Item -Recurse -Force -LiteralPath $OutputDirectory }
    $null = New-Item -ItemType Directory -Force -Path $OutputDirectory
    $sources = [ordered]@{}
    foreach ($entry in (Get-AssetMap $Info.Version).GetEnumerator()) {
        $source = Join-Path $PackOutput $entry.Value
        if (!(Test-Path -LiteralPath $source -PathType Leaf)) { throw "Velopack did not produce $($entry.Value)" }
        $sources[$entry.Key] = $source
    }
    if (!(Test-Path -LiteralPath $Executable -PathType Leaf)) { throw "Missing packed executable $Executable" }
    $sources[$PortableAsset] = $Executable
    $sums = foreach ($entry in $sources.GetEnumerator()) {
        $target = Join-Path $OutputDirectory $entry.Key
        Copy-Item -LiteralPath $entry.Value -Destination $target
        "$(Get-FileSha256 $target)  $($entry.Key)"
    }
    [IO.File]::WriteAllText((Join-Path $OutputDirectory 'SHA256SUMS.txt'), (($sums | Sort-Object { $_.Substring(66) }) -join "`n") + "`n")
}

function New-ReleasePackage {
    param($Info, [string]$OutputDirectory)
    $packOutput = Join-Path $Info.TargetDirectory 'velopack/out'
    $executable = Invoke-VelopackPack $Info $packOutput
    Copy-ReleaseAssets $Info $packOutput $executable $OutputDirectory
}

# True when $Data contains $Part byte for byte.
function Test-ContainsBytes {
    param([byte[]]$Data, [byte[]]$Part)
    $latin1 = [Text.Encoding]::Latin1
    return $latin1.GetString($Data).IndexOf($latin1.GetString($Part), [StringComparison]::Ordinal) -ge 0
}

function Test-WindowsX64Executable {
    param([IO.Stream]$Stream)
    $reader = [IO.BinaryReader]::new($Stream, [Text.Encoding]::UTF8, $true)
    try {
        $header = $reader.ReadBytes(64)
        if ($header.Length -ne 64 -or $header[0] -ne 0x4d -or $header[1] -ne 0x5a) {
            throw 'Release executable must be a Windows x64 PE binary'
        }
        $offset = [BitConverter]::ToInt32($header, 60)
        if ($offset -lt 64 -or $offset -gt 1MB) { throw 'Invalid PE header offset' }
        $null = $reader.ReadBytes($offset - 64)
        if ($reader.ReadUInt32() -ne 0x4550 -or $reader.ReadUInt16() -ne 0x8664) {
            throw 'Release executable must be a Windows x64 PE binary'
        }
    } finally { $reader.Dispose() }
}

# The tests replace this to check the rest of the package with a fixture exe.
function Get-ExecutableVersion {
    param([string]$Path)
    return (Get-Item -LiteralPath $Path).VersionInfo.ProductVersion
}

function Test-ReleasePackage {
    param($Info, [string]$OutputDirectory)
    $expected = Get-ExpectedAssets $Info.Version
    $actual = @(Get-ChildItem -LiteralPath $OutputDirectory -File | ForEach-Object Name | Sort-Object)
    if (($actual -join '|') -cne ($expected -join '|')) {
        throw "Unexpected release assets: $($actual -join ', '); expected $($expected -join ', ')"
    }
    foreach ($name in $expected) {
        if ((Get-Item -LiteralPath (Join-Path $OutputDirectory $name)).Length -eq 0) { throw "Empty release asset $name" }
    }

    $sums = @{}
    foreach ($line in (Get-Content -LiteralPath (Join-Path $OutputDirectory 'SHA256SUMS.txt'))) {
        if ($line -notmatch '^([0-9a-f]{64})  (\S+)$') { throw "Malformed SHA256SUMS.txt line: $line" }
        $sums[$Matches[2]] = $Matches[1]
    }
    foreach ($name in $expected | Where-Object { $_ -ne 'SHA256SUMS.txt' }) {
        if ($sums[$name] -cne (Get-FileSha256 (Join-Path $OutputDirectory $name))) {
            throw "Checksum does not match for $name"
        }
    }

    $package = "$PackId-$($Info.Version)-full.nupkg"
    $packagePath = Join-Path $OutputDirectory $package
    $feed = Get-Content -Raw -LiteralPath (Join-Path $OutputDirectory 'releases.win.json') | ConvertFrom-Json
    $entry = @($feed.Assets | Where-Object { $_.FileName -ceq $package })
    if ($entry.Count -ne 1 -or $entry[0].Version -cne $Info.Version -or $entry[0].Type -cne 'Full') {
        throw "releases.win.json must list $package as the full $($Info.Version) package"
    }
    if ($entry[0].SHA256 -ne (Get-FileSha256 $packagePath) -or $entry[0].Size -ne (Get-Item -LiteralPath $packagePath).Length) {
        throw "releases.win.json does not match $package"
    }

    $zip = [IO.Compression.ZipFile]::OpenRead($packagePath)
    $extracted = Join-Path ([IO.Path]::GetTempPath()) "wodoo-verify-$([guid]::NewGuid().ToString('N')).exe"
    try {
        foreach ($name in 'wodoo.exe', 'LICENSE.txt', 'THIRD-PARTY-NOTICES.html') {
            $file = $zip.GetEntry("lib/app/$name")
            if ($null -eq $file -or $file.Length -eq 0) { throw "$package must contain a nonempty $name" }
        }
        $stream = $zip.GetEntry('lib/app/wodoo.exe').Open()
        try { Test-WindowsX64Executable $stream } finally { $stream.Dispose() }
        [IO.Compression.ZipFileExtensions]::ExtractToFile($zip.GetEntry('lib/app/wodoo.exe'), $extracted)
        $version = Get-ExecutableVersion $extracted
        if ($version -cne $Info.Version) { throw "Packaged wodoo.exe reports version $version, not $($Info.Version)" }
        if ((Get-FileSha256 $extracted) -cne (Get-FileSha256 (Join-Path $OutputDirectory $PortableAsset))) {
            throw "$PortableAsset must be the packaged wodoo.exe"
        }
        # Settings → About opens the copies built into the exe, so they must be
        # the ones the package ships.
        $binary = [IO.File]::ReadAllBytes($extracted)
        foreach ($name in 'LICENSE.txt', 'THIRD-PARTY-NOTICES.html') {
            $stream = $zip.GetEntry("lib/app/$name").Open()
            $buffer = [IO.MemoryStream]::new()
            try { $stream.CopyTo($buffer) } finally { $stream.Dispose() }
            if (!(Test-ContainsBytes $binary $buffer.ToArray())) { throw "wodoo.exe must have the packaged $name built in" }
        }
    } finally {
        $zip.Dispose()
        Remove-Item -LiteralPath $extracted -ErrorAction SilentlyContinue
    }

    foreach ($name in 'wOdoo-Setup.exe') {
        $stream = [IO.File]::OpenRead((Join-Path $OutputDirectory $name))
        try { Test-WindowsX64Executable $stream } finally { $stream.Dispose() }
    }
}

function New-ReleaseDraft {
    param($Info, [string]$OutputDirectory)
    Test-ReleasePackage $Info $OutputDirectory
    $repo = $env:GITHUB_REPOSITORY
    if (!$repo) { throw 'Draft creation is intended for GitHub Actions (GITHUB_REPOSITORY is required)' }
    $assets = @(Get-ExpectedAssets $Info.Version | ForEach-Object { Join-Path $OutputDirectory $_ })
    $releases = (Invoke-Checked gh @('release', 'list', '--repo', $repo, '--limit', '10000', '--json', 'tagName,isDraft')) | ConvertFrom-Json
    if (@($releases | Where-Object tagName -CEQ $Info.Tag).Count) {
        $release = (Invoke-Checked gh @('release', 'view', $Info.Tag, '--repo', $repo, '--json', 'isDraft,targetCommitish,body')) | ConvertFrom-Json
        if (!$release.isDraft) { throw 'Release is already published; assets will not be changed' }
        if ($release.targetCommitish -cne $Info.Commit -or $release.body.Trim().Replace("`r`n", "`n") -cne $Info.Notes) {
            throw 'Existing draft does not match this release commit and notes; inspect it manually'
        }
        # Only this matching unpublished draft may have its incomplete assets replaced.
        $null = Invoke-Checked gh (@('release', 'upload', $Info.Tag) + $assets + @('--repo', $repo, '--clobber'))
    } else {
        $notesFile = Join-Path $OutputDirectory '..' 'release-notes.md'
        [IO.File]::WriteAllText($notesFile, $Info.Notes)
        $arguments = @('release', 'create', $Info.Tag) + $assets + @('--repo', $repo,
            '--verify-tag', '--draft', '--target', $Info.Commit, '--title', "wOdoo $($Info.Tag)", '--notes-file', $notesFile)
        if ($Info.Prerelease) { $arguments += '--prerelease' }
        $null = Invoke-Checked gh $arguments
    }
}

# Dot-source for the offline checks without executing a release operation.
if ($MyInvocation.InvocationName -ne '.') {
    if ($Preview -and ($Action -eq 'Draft' -or $Tag -or $RequireMain)) {
        throw '-Preview is only for packaging and verifying an untagged build'
    }
    $info = Get-ReleaseInfo $Tag -CheckMain:$RequireMain -AllowPreview:$Preview
    switch ($Action) {
        Validate { Write-Host "Validated $($info.Tag) at $($info.Commit)" }
        Package { New-ReleasePackage $info $Directory; Test-ReleasePackage $info $Directory; Write-Host "Packaged $($info.Tag) in $Directory" }
        Verify { Test-ReleasePackage $info $Directory; Write-Host "Verified $($info.Tag) assets in $Directory" }
        Draft { New-ReleaseDraft $info $Directory; Write-Host "Draft ready for $($info.Tag); not published" }
    }
}
