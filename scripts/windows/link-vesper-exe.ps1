param(
    [Parameter(Mandatory)][string]$Object,
    [Parameter(Mandatory)][string]$Plan,
    [Parameter(Mandatory)][string]$Out,
    [Parameter(Mandatory)][string]$LibraryDir
)

# Link the Windows x64 COFF object that the Stage 2 exe builder wrote for
# packages/vesper-cli (vesper-port-build --stage2-object) into vesper.exe, the
# way the Vesper CLI links a program: the object, the package objects named
# by its link plan, the plan's libraries and the static CRT. The Cranelift
# C-ABI static library comes from -LibraryDir (a crt-static build of
# vesper-cranelift-sys).

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false

$workspace = (Resolve-Path (Join-Path $PSScriptRoot '../..')).Path
$staticCrt = @('libcmt.lib', 'libucrt.lib', 'libvcruntime.lib', 'kernel32.lib')
# Named by `rustc --print native-static-libs` for vesper-cranelift-sys beyond
# the CRT and kernel32; the static library does not embed them.
$rustRuntime = @('ntdll.lib', 'userenv.lib', 'ws2_32.lib', 'dbghelp.lib', 'synchronization.lib', 'legacy_stdio_definitions.lib')
$crtNames = @('c', 'm')
$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'

function Enter-MsvcEnvironment {
    if (Get-Command cl.exe -CommandType Application -ErrorAction SilentlyContinue) { return }
    $installation = & $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
    if ($LASTEXITCODE -ne 0 -or !$installation) { throw 'Visual Studio with the C++ x64 tools was not found.' }
    Import-Module (Join-Path $installation 'Common7\Tools\Microsoft.VisualStudio.DevShell.dll')
    Enter-VsDevShell -VsInstallPath $installation -SkipAutomaticLocation -DevCmdArguments '-arch=x64 -host_arch=x64'
}

function Find-MsvcTool([string]$Name) {
    # Git for Windows puts its own link.exe first on PATH; take the MSVC one.
    $tool = Get-Command $Name -CommandType Application -All | Where-Object { $_.Source -like '*\VC\Tools\MSVC\*' } | Select-Object -First 1
    if (!$tool) { throw "$Name was not found in the MSVC tools." }
    return $tool.Source
}

function Invoke-Tool([string]$Tool, [string[]]$Arguments) {
    & $Tool @Arguments
    if ($LASTEXITCODE -ne 0) { throw "$Tool failed with exit code $LASTEXITCODE" }
}

Enter-MsvcEnvironment
$cl = Find-MsvcTool 'cl.exe'
$ml64 = Find-MsvcTool 'ml64.exe'
$link = Find-MsvcTool 'link.exe'

$objectPath = (Resolve-Path -LiteralPath $Object).Path
$libraryPath = (Resolve-Path -LiteralPath $LibraryDir).Path
$outPath = [IO.Path]::GetFullPath($Out, $PWD.ProviderPath)
$work = [IO.Directory]::CreateTempSubdirectory('vesper-link-')
try {
    $inputs = @()
    $libraries = @()
    $index = 0
    foreach ($line in Get-Content -LiteralPath $Plan) {
        if (!$line) { continue }
        $kind, $rest = $line -split ' ', 2
        if ($kind -ceq 'lib') {
            $name = ($rest -split ' ')[0]
            if ($name -cnotin $crtNames) { $libraries += "$name.lib" }
        } elseif ($kind -ceq 'obj') {
            $source = Join-Path $workspace $rest
            $compiled = Join-Path $work.FullName "package-object-$index.obj"
            $index++
            switch ([IO.Path]::GetExtension($source)) {
                '.c' { Invoke-Tool $cl @('/nologo', '/c', '/O2', '/MT', "/Fo$compiled", $source) }
                '.asm' { Invoke-Tool $ml64 @('/nologo', '/c', "/Fo$compiled", $source) }
                default { Copy-Item -LiteralPath $source -Destination $compiled }
            }
            $inputs += $compiled
        } else {
            throw "malformed link plan line: $line"
        }
    }
    $arguments = @('/NOLOGO', '/SUBSYSTEM:CONSOLE', '/MACHINE:X64', '/DEBUG:NONE', '/OPT:REF,ICF', "/OUT:$outPath", "/LIBPATH:$libraryPath", $objectPath) + $inputs + $libraries + $rustRuntime + $staticCrt
    Invoke-Tool $link $arguments
} finally {
    $work.Delete($true)
}
exit 0
