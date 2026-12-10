param(
    [Parameter(Mandatory)][string]$Vesper
)

# Build packages/vesper-vesperw (the vesperw.exe launcher, #7036) with the
# given vesper.exe and check what its Loom.toml `windows_subsystem = "windows"`
# promises: the executable is a GUI-subsystem PE file, and, run with its
# standard streams redirected, it starts the vesper.exe beside it and ends
# with that program's output and exit status.

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false

# The PE optional header's Subsystem field sits 68 bytes in, for PE32 and PE32+.
$subsystemOffset = 68
$guiSubsystem = 2
$consoleSubsystem = 3
$peSignatureOffset = 0x3c
$coffHeaderBytes = 20
$peSignatureBytes = 4
# Arguments whose answers the launcher must repeat: a success and a failure.
$argumentSets = @(@('--version'), @('no-such-command'))

function Get-PeSubsystem([string]$Path) {
    $bytes = [IO.File]::ReadAllBytes($Path)
    $header = [BitConverter]::ToInt32($bytes, $peSignatureOffset)
    return [BitConverter]::ToUInt16($bytes, $header + $peSignatureBytes + $coffHeaderBytes + $subsystemOffset)
}

function Invoke-Redirected([string]$Program, [string[]]$Arguments, [string]$Directory) {
    $stdout = Join-Path $Directory 'stdout.txt'
    $stderr = Join-Path $Directory 'stderr.txt'
    $process = Start-Process -FilePath $Program -ArgumentList $Arguments -Wait -PassThru -WindowStyle Hidden -RedirectStandardOutput $stdout -RedirectStandardError $stderr
    return [pscustomobject]@{
        Code = $process.ExitCode
        Output = (Get-Content -LiteralPath $stdout -Raw)
        Errors = (Get-Content -LiteralPath $stderr -Raw)
    }
}

$root = (Resolve-Path (Join-Path $PSScriptRoot '../..')).Path
$compiler = (Resolve-Path -LiteralPath $Vesper).Path
$work = [IO.Directory]::CreateTempSubdirectory('vesper-vesperw-')
try {
    $launcher = Join-Path $work.FullName 'vesperw.exe'
    Copy-Item -LiteralPath $compiler -Destination (Join-Path $work.FullName 'vesper.exe')
    # Forward slashes: the loader folds a package path's own backslashes
    # only since #7129 (a backslash package path lost its directory part).
    & $compiler build (($root -replace '\\', '/') + '/packages/vesper-vesperw') -o $launcher
    if ($LASTEXITCODE -ne 0) {
        throw "building vesperw.exe failed with exit code $LASTEXITCODE"
    }
    $subsystem = Get-PeSubsystem $launcher
    if ($subsystem -ne $guiSubsystem) {
        throw "vesperw.exe has PE subsystem $subsystem, expected $guiSubsystem (GUI)"
    }
    # Linked without the key, the compiler itself stays a console program.
    $console = Get-PeSubsystem $compiler
    if ($console -ne $consoleSubsystem) {
        throw "vesper.exe has PE subsystem $console, expected $consoleSubsystem (console)"
    }
    foreach ($arguments in $argumentSets) {
        $direct = Invoke-Redirected (Join-Path $work.FullName 'vesper.exe') $arguments $work.FullName
        $launched = Invoke-Redirected $launcher $arguments $work.FullName
        if ($launched.Code -ne $direct.Code) {
            throw "vesperw.exe $arguments ended with $($launched.Code), vesper.exe with $($direct.Code)"
        }
        if ($launched.Output -ne $direct.Output) {
            throw "vesperw.exe $arguments printed '$($launched.Output)', vesper.exe '$($direct.Output)'"
        }
        Write-Output "vesperw.exe $arguments : exit $($launched.Code), same output as vesper.exe"
    }
} finally {
    $work.Delete($true)
}
exit 0
