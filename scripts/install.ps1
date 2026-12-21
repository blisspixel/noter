[CmdletBinding()]
param(
    [Parameter()]
    [string]$Source,

    [Parameter()]
    [string]$InstallRoot,

    [Parameter()]
    [string]$Version = 'latest',

    [Parameter()]
    [switch]$FromSource,

    [Parameter()]
    [switch]$Binary,

    [Parameter()]
    [switch]$Uninstall,

    [Parameter()]
    [switch]$Check
)

# Installs Noter on Windows.
#
# From a checkout, this builds and installs the locked source with Cargo.
# Elsewhere, or with -Binary, it downloads a release archive, verifies its
# SHA-256 sidecar, and installs the binary. Everything runs from
# Install-Noter, so a download of this script that stops partway executes
# nothing.

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$NoterRepository = 'blisspixel/noter'

function Invoke-NoterCli {
    [CmdletBinding()]
    param(
        [Parameter(Mandatory)]
        [string]$Binary,

        [Parameter(Mandatory)]
        [string[]]$Arguments
    )

    $standardOutput = [System.IO.Path]::GetTempFileName()
    $standardError = [System.IO.Path]::GetTempFileName()
    try {
        $process = Start-Process -FilePath $Binary -ArgumentList $Arguments `
            -Wait -PassThru -WindowStyle Hidden `
            -RedirectStandardOutput $standardOutput -RedirectStandardError $standardError
        [PSCustomObject]@{
            ExitCode = $process.ExitCode
            StdOut = [string](Get-Content -LiteralPath $standardOutput -Raw)
            StdErr = [string](Get-Content -LiteralPath $standardError -Raw)
        }
    } finally {
        Remove-Item -LiteralPath $standardOutput, $standardError -Force
    }
}

# Returns the newest release tag, prereleases included. GitHub's
# releases/latest skips prereleases, so it cannot find one here.
function Get-NewestReleaseTag {
    try {
        $releases = Invoke-RestMethod -Uri "https://api.github.com/repos/$NoterRepository/releases?per_page=1" -UseBasicParsing
    } catch {
        throw "Could not ask GitHub for the newest release ($($_.Exception.Message)). GitHub limits anonymous requests; wait, or pass -Version 0.1.0-beta.1."
    }
    $newest = @($releases) | Select-Object -First 1
    if ($null -eq $newest -or [string]::IsNullOrWhiteSpace($newest.tag_name)) {
        throw 'Could not find a published Noter release.'
    }
    $newest.tag_name
}

function Assert-ValidReleaseTag {
    param([Parameter(Mandatory)][string]$Tag)

    if ($Tag.Length -gt 64 -or $Tag -notmatch '^v[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z-]+(\.[0-9A-Za-z-]+)*)?$') {
        throw "Invalid Noter release version '$Tag'."
    }
    $Tag
}

function Get-ReleaseTag {
    param([Parameter(Mandatory)][string]$Requested)

    $candidate = if ($Requested -eq 'latest') {
        Get-NewestReleaseTag
    } elseif ($Requested.StartsWith('v')) {
        $Requested
    } else {
        "v$Requested"
    }
    Assert-ValidReleaseTag -Tag $candidate
}

# Reads and writes the user PATH through the registry so %VARIABLE% entries
# stay unexpanded and the value keeps its REG_EXPAND_SZ type.
function Get-UserPathEntries {
    $key = Get-Item -LiteralPath 'HKCU:\Environment'
    $raw = [string]$key.GetValue('Path', '', [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
    @($raw -split ';' | Where-Object { -not [string]::IsNullOrWhiteSpace($_) })
}

function Set-UserPathEntries {
    param([Parameter(Mandatory)][AllowEmptyCollection()][string[]]$Entries)

    Set-ItemProperty -LiteralPath 'HKCU:\Environment' -Name 'Path' -Value ($Entries -join ';') -Type ExpandString
    # Tell running programs such as Explorer that the environment changed, so
    # terminals opened from them see the new PATH.
    if (-not ('Noter.EnvironmentBroadcast' -as [type])) {
        Add-Type -Namespace 'Noter' -Name 'EnvironmentBroadcast' -MemberDefinition @'
[System.Runtime.InteropServices.DllImport("user32.dll", SetLastError = true, CharSet = System.Runtime.InteropServices.CharSet.Unicode)]
public static extern System.IntPtr SendMessageTimeout(System.IntPtr hWnd, uint msg, System.UIntPtr wParam, string lParam, uint flags, uint timeout, out System.UIntPtr result);
'@
    }
    $result = [System.UIntPtr]::Zero
    [void][Noter.EnvironmentBroadcast]::SendMessageTimeout([System.IntPtr]0xffff, 0x1A, [System.UIntPtr]::Zero, 'Environment', 2, 5000, [ref]$result)
}

function Test-SamePath {
    param([string]$Left, [string]$Right)
    [string]::Equals($Left.TrimEnd('\'), $Right.TrimEnd('\'), [System.StringComparison]::OrdinalIgnoreCase)
}

function Get-InterruptedBinaryBackup {
    param([Parameter(Mandatory)][string]$PreviousBinary)

    $previous = Get-Item -LiteralPath $previousBinary -Force -ErrorAction SilentlyContinue
    if ($null -ne $previous -and
        ($previous.PSIsContainer -or ($previous.Attributes -band [System.IO.FileAttributes]::ReparsePoint))) {
        throw 'An interrupted install backup is not an ordinary file.'
    }
    $previous
}

function Restore-InterruptedBinaryInstall {
    param([Parameter(Mandatory)][string]$BinDir)

    $installedBinary = Join-Path $BinDir 'noter.exe'
    $previousBinary = Join-Path $BinDir 'noter.exe.old'
    $previous = Get-InterruptedBinaryBackup -PreviousBinary $previousBinary
    if ($null -eq $previous) {
        return
    }
    if (-not (Test-Path -LiteralPath $installedBinary)) {
        [System.IO.File]::Move($previousBinary, $installedBinary)
    }
}

function Install-VerifiedBinary {
    param(
        [Parameter(Mandatory)][string]$VerifiedBinary,
        [Parameter(Mandatory)][string]$BinDir
    )

    $installedBinary = Join-Path $BinDir 'noter.exe'
    $stagedBinary = Join-Path $BinDir ('noter.exe.new.' + [System.Guid]::NewGuid().ToString('N'))
    $previousBinary = Join-Path $BinDir 'noter.exe.old'
    $verifiedHash = (Get-FileHash -LiteralPath $VerifiedBinary -Algorithm SHA256).Hash
    try {
        $sourceStream = [System.IO.File]::Open(
            $VerifiedBinary, [System.IO.FileMode]::Open, [System.IO.FileAccess]::Read,
            [System.IO.FileShare]::Read
        )
        try {
            $stageStream = [System.IO.File]::Open(
                $stagedBinary, [System.IO.FileMode]::CreateNew,
                [System.IO.FileAccess]::Write, [System.IO.FileShare]::None
            )
            try {
                $sourceStream.CopyTo($stageStream)
                $stageStream.Flush($true)
            } finally {
                $stageStream.Dispose()
            }
        } finally {
            $sourceStream.Dispose()
        }
        if ((Get-FileHash -LiteralPath $stagedBinary -Algorithm SHA256).Hash -ne $verifiedHash) {
            throw 'The install stage changed while copying the verified executable.'
        }
        $hadPrevious = Test-Path -LiteralPath $installedBinary
        if ($null -ne (Get-InterruptedBinaryBackup -PreviousBinary $previousBinary)) {
            throw "Check the existing backup at '$previousBinary' before retrying."
        }
        if ($hadPrevious) {
            [System.IO.File]::Move($installedBinary, $previousBinary)
        }
        try {
            [System.IO.File]::Move($stagedBinary, $installedBinary)
        } catch {
            $installFailure = $_
            if ($hadPrevious) {
                try {
                    [System.IO.File]::Move($previousBinary, $installedBinary)
                } catch {
                    throw "Update failed ($installFailure). Restore failed ($_). Check the previous version at '$previousBinary'."
                }
            }
            throw $installFailure
        }
        if ($hadPrevious) {
            Remove-Item -LiteralPath $previousBinary -Force -ErrorAction SilentlyContinue
        }
    } finally {
        Remove-Item -LiteralPath $stagedBinary -Force -ErrorAction SilentlyContinue
    }
}

function Install-FromSource {
    param(
        [Parameter(Mandatory)][string]$ResolvedSource,
        [Parameter(Mandatory)][string]$ResolvedInstallRoot,
        [switch]$CheckOnly
    )

    if (-not $CheckOnly) {
        Restore-InterruptedBinaryInstall -BinDir (Join-Path $ResolvedInstallRoot 'bin')
    }

    $manifest = Join-Path $ResolvedSource 'Cargo.toml'
    if (-not (Test-Path -LiteralPath $manifest -PathType Leaf)) {
        throw "Noter source manifest not found at '$manifest'."
    }

    $cargo = Get-Command cargo -ErrorAction SilentlyContinue
    if ($null -eq $cargo) {
        throw 'Cargo is required. Install the Rust toolchain from https://rustup.rs, then retry.'
    }

    $metadataExitCode = 0
    Push-Location -LiteralPath $ResolvedSource
    try {
        $metadata = & $cargo.Source metadata --locked --no-deps --format-version 1 --manifest-path $manifest |
            ConvertFrom-Json
        $metadataExitCode = $LASTEXITCODE
    } finally {
        Pop-Location
    }
    if ($metadataExitCode -ne 0) {
        throw 'Cargo could not validate the locked Noter workspace.'
    }
    $noterPackage = $metadata.packages | Where-Object { $_.name -eq 'noter' } | Select-Object -First 1
    if ($null -eq $noterPackage) {
        throw "The workspace at '$ResolvedSource' does not contain the Noter package."
    }

    if ($CheckOnly) {
        Write-Output "Validated Noter $($noterPackage.version) at '$ResolvedSource'."
        return
    }

    $tempRoot = Join-Path ([System.IO.Path]::GetTempPath()) ('noter-source-' + [System.Guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $tempRoot | Out-Null
    try {
        $arguments = @(
            'install', '--path', $ResolvedSource, '--locked', '--force',
            '--root', $tempRoot
        )
        $installExitCode = 0
        Push-Location -LiteralPath $ResolvedSource
        try {
            & $cargo.Source @arguments
            $installExitCode = $LASTEXITCODE
        } finally {
            Pop-Location
        }
        if ($installExitCode -ne 0) {
            throw "Cargo failed to build Noter with exit code $installExitCode."
        }

        $stagedBinary = Join-Path $tempRoot 'bin\noter.exe'
        if (-not (Test-Path -LiteralPath $stagedBinary -PathType Leaf)) {
            throw "Cargo reported success, but the staged Noter executable was not found."
        }
        $versionResult = Invoke-NoterCli -Binary $stagedBinary -Arguments @('--version')
        $stagedVersion = $versionResult.StdOut.Trim()
        if (
            $versionResult.ExitCode -ne 0 -or
            -not [string]::IsNullOrEmpty($versionResult.StdErr) -or
            $stagedVersion -ne "noter $($noterPackage.version)"
        ) {
            throw "The staged executable did not report the expected Noter version $($noterPackage.version)."
        }

        $invalidResult = Invoke-NoterCli -Binary $stagedBinary -Arguments @('--theme', 'invalid')
        if (
            $invalidResult.ExitCode -ne 2 -or
            -not [string]::IsNullOrEmpty($invalidResult.StdOut) -or
            -not $invalidResult.StdErr.Contains('unknown theme `invalid`; expected system, light, dark, green, or amber') -or
            -not $invalidResult.StdErr.Contains('Try `noter --help`.')
        ) {
            throw 'The staged executable did not preserve the release command-line error contract.'
        }

        $binDir = Join-Path $ResolvedInstallRoot 'bin'
        New-Item -ItemType Directory -Path $binDir -Force | Out-Null
        Install-VerifiedBinary -VerifiedBinary $stagedBinary -BinDir $binDir
    } finally {
        Remove-Item -LiteralPath $tempRoot -Recurse -Force -ErrorAction SilentlyContinue
    }
    $installedBinary = Join-Path $ResolvedInstallRoot 'bin\noter.exe'
    Write-Output "Installed Noter $($noterPackage.version) at '$installedBinary'."
}

function Resolve-Sha256SidecarDigest {
    param(
        [Parameter(Mandatory)][AllowEmptyString()][string]$RawChecksum,
        [Parameter(Mandatory)][string]$ArchiveName
    )

    $lines = @(
        $RawChecksum -split "`r?`n" |
            ForEach-Object { $_.Trim() } |
            Where-Object { $_ -ne '' }
    )
    if ($lines.Count -ne 1) {
        throw "Invalid checksum sidecar for $ArchiveName."
    }

    $checksumTokens = @($lines[0] -split '\s+' | Where-Object { $_ -ne '' })
    if ($checksumTokens.Count -lt 1 -or $checksumTokens.Count -gt 2) {
        throw "Invalid checksum sidecar for $ArchiveName."
    }

    $expectedHash = $checksumTokens[0].ToLowerInvariant()
    if ($expectedHash -notmatch '^[0-9a-f]{64}$') {
        throw "Invalid checksum sidecar for $ArchiveName."
    }
    if ($checksumTokens.Count -eq 2) {
        $sidecarFile = $checksumTokens[1].TrimStart('*')
        if ($sidecarFile -ne $ArchiveName) {
            throw "Checksum sidecar filename mismatch for ${ArchiveName}: got '$sidecarFile'."
        }
    }
    return $expectedHash
}

function Install-FromRelease {
    param(
        [Parameter(Mandatory)][string]$RequestedVersion,
        [Parameter(Mandatory)][string]$ResolvedInstallRoot,
        [switch]$CheckOnly
    )

    if (-not $CheckOnly) {
        $binDir = Join-Path $ResolvedInstallRoot 'bin'
        New-Item -ItemType Directory -Path $binDir -Force | Out-Null
        Restore-InterruptedBinaryInstall -BinDir $binDir
    }

    # Only an x64 build is published. Windows on ARM runs it through x64
    # emulation.
    $target = 'x86_64-pc-windows-msvc'
    $tag = Get-ReleaseTag -Requested $RequestedVersion
    $archiveName = "noter-$target.zip"
    $archiveUrl = "https://github.com/$NoterRepository/releases/download/$tag/$archiveName"

    if ($CheckOnly) {
        Write-Output "Validated release $tag for $target from $archiveUrl."
        return
    }

    $tempDir = Join-Path ([System.IO.Path]::GetTempPath()) ('noter-install-' + [System.Guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $tempDir -Force | Out-Null
    try {
        $tempArchive = Join-Path $tempDir $archiveName
        $tempChecksum = Join-Path $tempDir "$archiveName.sha256"
        Write-Host "Downloading Noter $tag for $target..."
        Invoke-WebRequest -Uri $archiveUrl -OutFile $tempArchive -UseBasicParsing
        Invoke-WebRequest -Uri "$archiveUrl.sha256" -OutFile $tempChecksum -UseBasicParsing

        # The sidecar comes from the same release, so this proves the archive
        # arrived intact, not who built it. INSTALLATION.md shows how to verify
        # the GitHub build attestation as well.
        # The sidecar reads "<hash> *<file>". Split with a pattern: String.Split
        # with a string argument splits on characters in Windows PowerShell 5.1
        # but on the whole string in PowerShell 7.
        $rawChecksum = [string](Get-Content -LiteralPath $tempChecksum -Raw)
        $expectedHash = Resolve-Sha256SidecarDigest -RawChecksum $rawChecksum -ArchiveName $archiveName
        $actualHash = (Get-FileHash -LiteralPath $tempArchive -Algorithm SHA256).Hash.ToLowerInvariant()
        if ($actualHash -ne $expectedHash) {
            throw "Checksum mismatch for ${archiveName}: expected $expectedHash, got $actualHash."
        }

        $extractDir = Join-Path $tempDir 'extracted'
        Expand-Archive -LiteralPath $tempArchive -DestinationPath $extractDir -Force
        $extractedBinary = Get-ChildItem -LiteralPath $extractDir -Filter 'noter.exe' -File -Recurse |
            Where-Object { -not ($_.Attributes -band [System.IO.FileAttributes]::ReparsePoint) } |
            Select-Object -First 1
        if ($null -eq $extractedBinary) {
            throw 'The release archive did not contain noter.exe.'
        }
        $expectedVersion = "noter $($tag.Substring(1))"
        $versionResult = Invoke-NoterCli -Binary $extractedBinary.FullName -Arguments @('--version')
        $stagedVersion = $versionResult.StdOut.Trim()
        if ($versionResult.ExitCode -ne 0 -or -not [string]::IsNullOrWhiteSpace($versionResult.StdErr) -or $stagedVersion -ne $expectedVersion) {
            throw "The downloaded binary reported '$stagedVersion' (exit $($versionResult.ExitCode)), expected '$expectedVersion'."
        }

        # Copy the new file beside the destination first, so the final step
        # is a rename on one volume. A running noter.exe cannot be
        # overwritten but can be renamed, so move it aside, rename the new
        # file into place, and restore the old one if that fails.
        Install-VerifiedBinary -VerifiedBinary $extractedBinary.FullName -BinDir $binDir
        $installedBinary = Join-Path $binDir 'noter.exe'

        $entries = @(Get-UserPathEntries)
        if (-not ($entries | Where-Object { Test-SamePath $_ $binDir })) {
            Set-UserPathEntries -Entries (@($entries) + $binDir)
            Write-Output "Added $binDir to your user PATH. Open a new terminal to run noter by name."
        }
        Write-Output "Installed $stagedVersion at '$installedBinary'."
    } finally {
        Remove-Item -LiteralPath $tempDir -Recurse -Force -ErrorAction SilentlyContinue
    }
}

function Uninstall-Noter {
    param(
        [Parameter(Mandatory)][string]$ResolvedInstallRoot,
        [switch]$CheckOnly
    )

    $binDir = Join-Path $ResolvedInstallRoot 'bin'
    $installedBinary = Join-Path $binDir 'noter.exe'
    $previousBinary = Join-Path $binDir 'noter.exe.old'
    if ($CheckOnly) {
        Write-Output "Would remove '$installedBinary' and any retained '$previousBinary'."
        return
    }
    $previous = Get-InterruptedBinaryBackup -PreviousBinary $previousBinary
    if ($null -ne $previous) {
        Remove-Item -LiteralPath $previousBinary -Force
    }
    if (Test-Path -LiteralPath $installedBinary) {
        Remove-Item -LiteralPath $installedBinary -Force
        Write-Output "Removed '$installedBinary'. Documents and settings were not touched."
    } elseif ($null -ne $previous) {
        Write-Output "Removed the retained Noter binary at '$previousBinary'. Documents and settings were not touched."
    } else {
        Write-Output "No Noter binary at '$installedBinary'."
    }
    $entries = @(Get-UserPathEntries)
    $remaining = @($entries | Where-Object { -not (Test-SamePath $_ $binDir) })
    $otherFiles = @(Get-ChildItem -LiteralPath $binDir -ErrorAction SilentlyContinue)
    if ($remaining.Count -ne $entries.Count -and $otherFiles.Count -eq 0) {
        Set-UserPathEntries -Entries $remaining
        Write-Output "Removed $binDir from your user PATH."
    }
}

function Install-Noter {
    param(
        [string]$Source,
        [string]$InstallRoot,
        [string]$Version = 'latest',
        [switch]$FromSource,
        [switch]$Binary,
        [switch]$Uninstall,
        [switch]$Check
    )

    # PowerShell 5.1 defaults to older TLS and draws a slow progress bar for
    # every downloaded block.
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
    $ProgressPreference = 'SilentlyContinue'

    $sourceCandidate = if (-not [string]::IsNullOrWhiteSpace($Source)) {
        (Resolve-Path -LiteralPath $Source).Path
    } elseif (-not [string]::IsNullOrWhiteSpace($PSScriptRoot)) {
        # A file under scripts/ of a checkout. Run through Invoke-Expression,
        # there is no script root and no checkout is assumed.
        $parent = Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..') -ErrorAction SilentlyContinue
        if ($null -ne $parent -and (Select-String -LiteralPath (Join-Path $parent.Path 'Cargo.toml') -Pattern '^name = "noter"$' -Quiet -ErrorAction SilentlyContinue)) {
            $parent.Path
        }
    }
    $useSource = -not $Binary -and ($FromSource -or -not [string]::IsNullOrWhiteSpace($Source) -or $null -ne $sourceCandidate)
    if ($useSource -and $null -eq $sourceCandidate) {
        throw '-FromSource needs a checkout; run the script from one or pass -Source PATH.'
    }
    if ($useSource -and $Version -ne 'latest') {
        throw '-Version selects a release download; add -Binary, or omit -Version to build this checkout.'
    }

    $cargoHome = if ([string]::IsNullOrWhiteSpace($env:CARGO_HOME)) {
        Join-Path $env:USERPROFILE '.cargo'
    } else {
        [System.IO.Path]::GetFullPath($env:CARGO_HOME)
    }
    if (-not [string]::IsNullOrWhiteSpace($env:CARGO_HOME)) {
        $env:CARGO_HOME = $cargoHome
    }
    $resolvedInstallRoot = if (-not [string]::IsNullOrWhiteSpace($InstallRoot)) {
        [System.IO.Path]::GetFullPath($InstallRoot)
    } elseif (-not [string]::IsNullOrWhiteSpace($env:CARGO_INSTALL_ROOT)) {
        [System.IO.Path]::GetFullPath($env:CARGO_INSTALL_ROOT)
    } elseif ($useSource) {
        $cargoHome
    } elseif (-not [string]::IsNullOrWhiteSpace($env:LOCALAPPDATA)) {
        Join-Path $env:LOCALAPPDATA 'Programs\Noter'
    } else {
        throw 'An installation root could not be determined; pass -InstallRoot.'
    }

    if ($Uninstall) {
        Uninstall-Noter -ResolvedInstallRoot $resolvedInstallRoot -CheckOnly:$Check
    } elseif ($useSource) {
        Install-FromSource -ResolvedSource $sourceCandidate -ResolvedInstallRoot $resolvedInstallRoot -CheckOnly:$Check
    } else {
        Install-FromRelease -RequestedVersion $Version -ResolvedInstallRoot $resolvedInstallRoot -CheckOnly:$Check
    }
}

Install-Noter @PSBoundParameters
