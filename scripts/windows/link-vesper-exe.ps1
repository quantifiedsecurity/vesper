param(
    [Parameter(Mandatory)][string]$Object,
    [Parameter(Mandatory)][string]$Plan,
    [Parameter(Mandatory)][string]$Workspace,
    [Parameter(Mandatory)][string]$Out
)

# Link the Windows x64 COFF object that the Stage 2 exe builder wrote for
# packages/vesper-cli (`aspect ci build-stage2-cli-object`) into vesper.exe, the
# way the Vesper CLI links a program: the object, the package objects named
# by its link plan, the plan's libraries and the static CRT. Use the SH7
# inputs bundled with the object. The checkout has different host sources.

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false

$inputRoot = (Resolve-Path -LiteralPath $Workspace).Path
$staticCrt = @('libcmt.lib', 'libucrt.lib', 'libvcruntime.lib', 'kernel32.lib')
$crtNames = @('c', 'm')
$libraryEntry = 'lib'
$objectEntry = 'obj'
$libraryPattern = '^([A-Za-z0-9_][A-Za-z0-9_.+-]*) [sd]$'
$forbiddenBackend = 'cranelift'
$objectExtensions = @('.obj', '.o')
$targetTriple = 'x86_64-pc-windows-msvc'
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
$outPath = [IO.Path]::GetFullPath($Out, $PWD.ProviderPath)
$work = [IO.Directory]::CreateTempSubdirectory('vesper-link-')
try {
    $inputs = @()
    $index = 0
    foreach ($line in Get-Content -LiteralPath $Plan) {
        if ($line -match $forbiddenBackend) { throw "SH7 link plan depends on Cranelift: $line" }
        $kind, $rest = $line -split ' ', 2
        if ($kind -ceq $libraryEntry -and $rest -cmatch $libraryPattern) {
            $name = $Matches[1]
            if ($name -cnotin $crtNames) { $inputs += "$name.lib" }
        } elseif ($kind -ceq $objectEntry -and $rest) {
            if ([IO.Path]::IsPathRooted($rest) -or $rest.Contains('\') -or ($rest -split '/') -contains '..') {
                throw "invalid package object path: $rest"
            }
            $source = (Resolve-Path -LiteralPath (Join-Path $inputRoot $rest)).Path
            if ([IO.Path]::GetExtension($source) -in $objectExtensions) {
                $inputs += $source
                continue
            }
            $compiled = Join-Path $work.FullName "package-object-$index.obj"
            $index++
            switch ([IO.Path]::GetExtension($source)) {
                '.c' { Invoke-Tool $cl @('/nologo', '/c', '/O2', '/MT', "/Fo$compiled", $source) }
                '.asm' { Invoke-Tool $ml64 @('/nologo', '/c', "/Fo$compiled", $source) }
                '.s' { Invoke-Tool 'clang.exe' @("--target=$targetTriple", '-c', '-o', $compiled, $source) }
                default { throw "unsupported package object: $rest" }
            }
            $inputs += $compiled
        } else {
            throw "malformed link plan line: $line"
        }
    }
    if (!$inputs.Count) { throw 'The CLI link plan has no package inputs.' }
    $arguments = @('/NOLOGO', '/SUBSYSTEM:CONSOLE', '/MACHINE:X64', '/STACK:67108864', '/DEBUG:NONE', '/OPT:REF,ICF', "/OUT:$outPath", $objectPath) + $inputs + $staticCrt
    Invoke-Tool $link $arguments
} finally {
    $work.Delete($true)
}
exit 0
