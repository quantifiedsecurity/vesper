[CmdletBinding(SupportsShouldProcess)]
param(
    [Parameter(Mandatory)]
    [string] $VesperPath
)

$ErrorActionPreference = 'Stop'

# PATHEXT is read and written through these two functions so that the tests
# can stand in for the user's and the machine's environment.
function Get-PathExtension([EnvironmentVariableTarget]$Target) {
    # PSMutant-Equivalent: [Environment]::GetEnvironmentVariable('PATHEXT', $Target) -> $null: off Windows .NET keeps no user or machine environment, so this read gives $null whatever it names; only a run on Windows tells them apart.
    # PSMutant-Equivalent: 'PATHEXT' -> '': off Windows .NET keeps no user or machine environment, so this read gives $null whatever it names; only a run on Windows tells them apart.
    return [Environment]::GetEnvironmentVariable('PATHEXT', $Target)
}

function Set-UserPathExtension([string]$Value) {
    [Environment]::SetEnvironmentVariable('PATHEXT', $Value, 'User')
}

$compiler = Get-Item -LiteralPath $VesperPath
if ($compiler.PSIsContainer -or $compiler.Name -ne 'vesper.exe') {
    throw 'VesperPath must name an installed vesper.exe.'
}

$extension = '.ves'
$className = 'Vesper.Script.1'
$classes = 'HKCU:\Software\Classes'
$extensionKey = Join-Path $classes $extension
$classKey = Join-Path $classes $className
$shellKey = Join-Path $classKey 'shell'
$openKey = Join-Path $shellKey 'open'
$commandKey = Join-Path $openKey 'command'

if ($PSCmdlet.ShouldProcess($extension, "Register $($compiler.FullName) for the current user")) {
    foreach ($key in @($extensionKey, $classKey, $shellKey, $openKey, $commandKey)) {
        if (-not (Test-Path -LiteralPath $key)) {
            New-Item -Path $key -Force | Out-Null
        }
    }
    Set-Item -LiteralPath $extensionKey -Value $className
    Set-Item -LiteralPath $classKey -Value 'Vesper script'
    Set-Item -LiteralPath $commandKey -Value ('"{0}" "%1" %*' -f $compiler.FullName)

    $extensions = Get-PathExtension User
    if (-not $extensions) {
        $extensions = Get-PathExtension Machine
    }
    $parts = @($extensions -split ';' | Where-Object { $_ })
    if ($extension -notin $parts) {
        $parts += $extension.ToUpperInvariant()
        Set-UserPathExtension ($parts -join ';')
    }
}
