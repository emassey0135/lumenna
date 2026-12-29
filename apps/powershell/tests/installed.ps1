<#
.SYNOPSIS
Checks the module as a person gets it, in whichever PowerShell runs this script: found, loaded and
able to run its lum. Exits with 1, saying why, where it is not.

.DESCRIPTION
Run by the release builds over what was installed (the Windows installer's module, the MSIX's), in a
process of its own for each PowerShell, since the module keeps a lum running for its session.

.PARAMETER Module
The module's folder, where PowerShell does not find it by itself: the MSIX's.

.PARAMETER Version
The version it is to be.
#>
param(
    [string] $Module,
    [Parameter(Mandatory)] [string] $Version
)
$ErrorActionPreference = 'Stop'
trap { Write-Output "PowerShell $($PSVersionTable.PSVersion): $_"; exit 1 }

# With no folder given, by nothing but its cmdlet's name.
if ($Module) { Import-Module $Module }
$operations = @(Get-LumennaOperation)
if (-not $operations.Count) { throw 'Get-LumennaOperation wrote nothing' }
$found = Get-Module Lumenna
if ("$($found.Version)" -ne $Version) { throw "the module at $($found.ModuleBase) is $($found.Version), not $Version" }
Write-Output "PowerShell $($PSVersionTable.PSVersion) ran the module at $($found.ModuleBase)"
