# Shared helpers for the Pester suites beside this file.
#
# A script under test runs in this process and this runspace, so Pester's
# coverage and PSMutant see every line it executes, but in a pipeline of its
# own, as a workflow step runs it: there an error that ends a statement does
# not end the script unless the script asks for that, which a script run
# inside Pester's own `try` could never show. Each tool or command a script
# calls is faked: for the length of the run, a global alias under the exact
# name or path the script invokes leads to a function that records the call,
# sets $LASTEXITCODE and runs the fake's behaviour. An alias wins over a
# cmdlet, a function, a script file and an executable of the same name.
#
# A behaviour runs inside the script under test, where a test's own variables
# are out of reach, so it reads what a test gives it from $global:Fake, which
# Reset-FakeTool empties.

function Reset-FakeTool {
    if ($global:VesperFakeTools) {
        foreach ($tool in $global:VesperFakeTools.Values) {
            Remove-Item -LiteralPath ("Function:\" + $tool.Function) -Force -ErrorAction SilentlyContinue
        }
    }
    $global:VesperFakeTools = @{}
    $global:VesperFakeToolCount = 0
    $global:VesperFakeCalls = [Collections.Generic.List[object]]::new()
    $global:VesperFakeAliases = [Collections.Generic.List[string]]::new()
    $global:Fake = @{}
}

function Add-FakeTool {
    param(
        [Parameter(Mandatory)][string]$Name,
        [scriptblock]$Behavior = {},
        [int]$ExitCode = 0
    )
    # A tool added again keeps its function, so no two tools share one.
    $existing = $global:VesperFakeTools[$Name]
    if ($existing) {
        $function = $existing.Function
    } else {
        $function = 'Invoke-VesperFakeTool' + $global:VesperFakeToolCount
        $global:VesperFakeToolCount++
    }
    $quoted = $Name.Replace("'", "''")
    $body = [scriptblock]::Create("Invoke-FakeTool -FakeName '$quoted' -FakeArguments `$args")
    Set-Item -LiteralPath "Function:\global:$function" -Value $body
    $global:VesperFakeTools[$Name] = [pscustomobject]@{ Behavior = $Behavior; ExitCode = $ExitCode; Function = $function }
}

function Remove-FakeTool([string]$Name) {
    $tool = $global:VesperFakeTools[$Name]
    if ($tool) {
        Remove-Item -LiteralPath ("Function:\" + $tool.Function) -Force
        $global:VesperFakeTools.Remove($Name)
    }
}

function global:Invoke-FakeTool {
    param([string]$FakeName, [object[]]$FakeArguments = @())
    $tool = $global:VesperFakeTools[$FakeName]
    $arguments = [string[]]@($FakeArguments)
    $global:VesperFakeCalls.Add([pscustomobject]@{
            Name = $FakeName
            Arguments = $arguments
            Location = (Get-Location).ProviderPath
        })
    $global:LASTEXITCODE = $tool.ExitCode
    & $tool.Behavior $arguments
}

# For a behaviour: makes the fake tool $Tool answer to $Name as well, for the
# rest of the run, as for a program the fake just built.
function global:Add-FakeAlias([string]$Name, [string]$Tool) {
    Set-Alias -Name $Name -Value $global:VesperFakeTools[$Tool].Function -Scope Global -Force
    $global:VesperFakeAliases.Add($Name)
}

function Get-FakeCall([string]$Name) {
    return @($global:VesperFakeCalls | Where-Object Name -CEQ $Name)
}

# Runs a script the way a workflow step does, and returns what it printed, the
# errors it reported, what it wrote to the console's error stream, its exit
# status and the error that ended it, if one did.
function Invoke-ScriptUnderTest {
    param(
        [Parameter(Mandatory)][string]$Path,
        [object[]]$Arguments = @(),
        [hashtable]$Parameters = @{}
    )
    $console = [IO.StringWriter]::new()
    $previous = [Console]::Error
    $location = Get-Location
    $failure = $null
    $collected = [Management.Automation.PSDataCollection[psobject]]::new()
    $global:LASTEXITCODE = 0
    $pipeline = [powershell]::Create([Management.Automation.RunspaceMode]::CurrentRunspace)
    [void]$pipeline.AddCommand($Path)
    foreach ($argument in $Arguments) { [void]$pipeline.AddArgument($argument) }
    [void]$pipeline.AddParameters($Parameters)
    foreach ($name in $global:VesperFakeTools.Keys) {
        Set-Alias -Name $name -Value $global:VesperFakeTools[$name].Function -Scope Global -Force
    }
    [Console]::SetError($console)
    try {
        $pipeline.Invoke($null, $collected)
    } catch {
        $failure = $_.Exception.InnerException
    } finally {
        [Console]::SetError($previous)
        foreach ($name in @($global:VesperFakeTools.Keys) + $global:VesperFakeAliases) {
            Remove-Alias -Name $name -Scope Global -Force -ErrorAction SilentlyContinue
        }
        Set-Location -LiteralPath $location.ProviderPath
    }
    $result = [pscustomobject]@{
        Output = @($collected)
        Reported = @($pipeline.Streams.Error)
        Errors = $console.ToString()
        ExitCode = $global:LASTEXITCODE
        Failure = $failure
    }
    $pipeline.Dispose()
    return $result
}

# Clears environment variables for one test and returns what they held, for
# Restore-Environment.
function Clear-TestEnvironment([string[]]$Names) {
    $saved = @{}
    foreach ($name in $Names) {
        $saved[$name] = [Environment]::GetEnvironmentVariable($name)
        [Environment]::SetEnvironmentVariable($name, $null)
    }
    return $saved
}

function Restore-Environment([hashtable]$Saved) {
    foreach ($name in $Saved.Keys) {
        [Environment]::SetEnvironmentVariable($name, $Saved[$name])
    }
}

# The directory of the scripts under test, without the tests' own `..` in it,
# as $PSScriptRoot reads inside those scripts.
$WindowsScripts = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))

function Get-ScriptUnderTest([string]$Name) {
    return Join-Path $WindowsScripts $Name
}

# A real executable that fails, for the checks that only a native command can
# reach, such as $PSNativeCommandUseErrorActionPreference: a link named $Name
# to this PowerShell, which refuses the arguments a script passes it and exits
# nonzero.
function New-FailingExecutable {
    param([Parameter(Mandatory)][string]$Directory, [Parameter(Mandatory)][string]$Name)
    $pwsh = (Get-Process -Id $PID).Path
    [void][IO.Directory]::CreateDirectory($Directory)
    $link = Join-Path $Directory $Name
    if ($IsWindows) {
        if (!$link.EndsWith('.exe', [StringComparison]::OrdinalIgnoreCase)) { $link += '.exe' }
        New-Item -ItemType HardLink -Path $link -Target $pwsh | Out-Null
    } else {
        New-Item -ItemType SymbolicLink -Path $link -Target $pwsh | Out-Null
    }
    return $link
}
