param(
    # Run the Pester suites only, without the slower mutation run.
    [switch]$SkipMutation
)

# Run the Pester suites beside this file for the PowerShell entry points in
# scripts/windows, then PSMutant over the same scripts with
# psmutant.config.json, which fails the run when any mutant survives.
# `aspect ci tests powershell` runs this.

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true

# Pinned so that every run, local or in CI, tests with the same tools.
$pesterVersion = '5.7.1'
$psMutantVersion = '0.9.3'
$gallery = 'PSGallery'
# PSMutant 0.9.3 is on neither the PowerShell Gallery nor a release tag, so it
# is fetched from its repository at the commit this suite was measured with.
$psMutantRepository = 'https://github.com/Fortigi/PSMutant.git'
$psMutantCommit = '240b644d2b8c6828afadcd190c21442cf4523de4'
$passed = 'Passed'
$root = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '../../..'))

function Import-PinnedModule([string]$Name, [string]$Version) {
    $installed = Get-Module -ListAvailable -Name $Name | Where-Object { $_.Version -eq [version]$Version }
    if (!$installed) {
        Install-Module -Name $Name -RequiredVersion $Version -Repository $gallery -Scope CurrentUser -Force -SkipPublisherCheck
    }
    Import-Module -Name $Name -RequiredVersion $Version
}

function Import-PSMutant {
    $directory = Join-Path $root "target/psmutant/PSMutant-$psMutantCommit"
    $manifest = Join-Path $directory 'PSMutant.psd1'
    if (!(Test-Path -LiteralPath $manifest)) {
        git init --quiet $directory
        git -C $directory fetch --quiet --depth 1 $psMutantRepository $psMutantCommit
        git -C $directory checkout --quiet FETCH_HEAD
    }
    Import-Module -Name $manifest -RequiredVersion $psMutantVersion
}

Import-PinnedModule 'Pester' $pesterVersion
$configuration = New-PesterConfiguration
$configuration.Run.Path = $PSScriptRoot
$configuration.Run.PassThru = $true
$tests = Invoke-Pester -Configuration $configuration
if ($tests.Result -cne $passed) {
    [Console]::Error.WriteLine("PowerShell tests did not pass: $($tests.FailedCount) failed")
    exit 1
}
if ($SkipMutation) { exit 0 }

Import-PSMutant
Push-Location -LiteralPath $root
try {
    $mutation = Invoke-PSMutation -ConfigFile (Join-Path $PSScriptRoot 'psmutant.config.json')
} finally {
    Pop-Location
}
exit $mutation.ExitCode
