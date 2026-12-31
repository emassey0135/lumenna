# Lumenna in PowerShell: every operation an assistant can do (the core's assistant table) as a
# cmdlet, over one `lum rpc` for the module's session (Lumenna.Rpc.ps1). The cmdlets themselves
# are written from the table into Lumenna.Operations.ps1; what is here is what each of them
# shares: running an operation, its record as objects, a refusal as an error record, and
# completion through `lum`.
#
# Windows PowerShell 5.1 and PowerShell 7 alike: no classes, no `??`.

. (Join-Path $PSScriptRoot 'Lumenna.Rpc.ps1')
. (Join-Path $PSScriptRoot 'Lumenna.Operations.ps1')

# The servers stop with the module.
$ExecutionContext.SessionState.Module.OnRemove = { Stop-LumennaServers }

# The listings a record holds, by its `result`: each item is written to the pipeline by itself,
# so `Get-LumennaTask | Complete-LumennaTask` binds each task's id.
$script:Listings = @{
    rows       = @{ Property = 'rows'; Type = 'Lumenna.Row' }
    filters    = @{ Property = 'filters'; Type = 'Lumenna.Filter' }
    templates  = @{ Property = 'templates'; Type = 'Lumenna.Template' }
    calendars  = @{ Property = 'calendars'; Type = 'Lumenna.Calendar' }
    reminders  = @{ Property = 'reminders'; Type = 'Lumenna.Reminder' }
    choices    = @{ Property = 'choices'; Type = 'Lumenna.Choice' }
    operations = @{ Property = 'operations'; Type = 'Lumenna.Operation' }
}

# The profile a cmdlet was given, else LUMENNA_PROFILE's as it is now, as a whole path: relative
# to PowerShell's location (`$Paths`, a session state's), which is not the process's that `lum`
# would resolve it against. $null for the platform's own.
function Resolve-LumennaProfile($Paths, [string] $ProfileDirectory) {
    if (-not $ProfileDirectory) { $ProfileDirectory = $env:LUMENNA_PROFILE }
    if (-not $ProfileDirectory) { return $null }
    $Paths.GetUnresolvedProviderPathFromPSPath($ProfileDirectory)
}

# Puts an argument into what goes to the server, as it is to go: a switch as true or false, and an
# array plain, since one wrapped as a PSObject is written by Windows PowerShell's ConvertTo-Json as
# an object with `value` and `Count`. Assigned here rather than returned, since what a function
# returns comes through the pipeline, which may wrap it again.
function Set-LumennaArgument([hashtable] $Into, [string] $Name, $Value) {
    if ($Value -is [System.Management.Automation.SwitchParameter]) {
        $Into[$Name] = $Value.IsPresent
    } elseif ($Value -is [array]) {
        $Into[$Name] = [object[]] @($Value | ForEach-Object { $_ })
    } else {
        $Into[$Name] = $Value
    }
}

function New-LumennaError([string] $Reason, [string] $Id, [System.Management.Automation.ErrorCategory] $Category, $Target) {
    $exception = New-Object System.InvalidOperationException $Reason
    $record = New-Object System.Management.Automation.ErrorRecord $exception, $Id, $Category, $Target
    $record.ErrorDetails = New-Object System.Management.Automation.ErrorDetails $Reason
    $record
}

# Asks the profile's server, and gives back its record, or writes its refusal as an error record
# carrying the core's sentence and gives back nothing.
function Invoke-LumennaRequest {
    param(
        $Cmdlet,
        [string] $Method,
        $Params = @{},
        [string] $ProfileDirectory,
        [string] $ErrorId,
        $Target
    )
    $reply = Invoke-LumennaRpc -Method $Method -Params $Params -ProfileDirectory $ProfileDirectory
    if ($null -eq $reply) {
        $Cmdlet.ThrowTerminatingError((New-LumennaError 'lum was not found: install Lumenna, or put lum on PATH.' 'Lumenna.LumNotFound' ObjectNotFound $null))
    }
    if ($reply.PSObject.Properties['error']) {
        $Cmdlet.WriteError((New-LumennaError $reply.error.message $ErrorId InvalidOperation $Target))
        return
    }
    $reply.result
}

# A record from the envelope as objects: a listing's items one by one, anything else whole, each
# named `Lumenna.<Kind>` for its format. Notices are warnings; a listing's announcement, and the
# filter's readback, are verbose.
function Write-LumennaRecord($Cmdlet, $Response) {
    $notices = $Response.PSObject.Properties['notices']
    if ($notices) { foreach ($notice in @($notices.Value)) { $Cmdlet.WriteWarning($notice) } }
    $kind = $Response.result
    $listing = $script:Listings[$kind]
    if ($listing) {
        $query = $Response.PSObject.Properties['query']
        if ($query -and $query.Value) { $Cmdlet.WriteVerbose($query.Value.description) }
        $Cmdlet.WriteVerbose($Response.announcement)
        foreach ($item in @($Response.($listing.Property))) {
            $item.PSObject.TypeNames.Insert(0, $listing.Type)
            $Cmdlet.WriteObject($item)
        }
        return
    }
    foreach ($envelope in 'version', 'result', 'notices') { $Response.PSObject.Properties.Remove($envelope) }
    $type = (($kind -split '_') | ForEach-Object { $_.Substring(0, 1).ToUpperInvariant() + $_.Substring(1) }) -join ''
    $Response.PSObject.TypeNames.Insert(0, "Lumenna.$type")
    $Cmdlet.WriteObject($Response)
}

# Whether an operation goes ahead: -WhatIf and -Confirm on whatever writes, asking as its own
# impact says, with `confirm` put into what is given (`$Given`) once that is answered. `confirm`
# given already is the person's answer: true, it asks as any other that removes; false, it is
# refused by the core. An operation this module does not know, of a newer `lum`, is taken to write.
function Test-LumennaGoAhead($Cmdlet, [string] $Operation, [hashtable] $Given, [string] $Target, $Bound) {
    $op = $script:Operations[$Operation]
    if (-not $op) { $op = @{ Title = $Operation; Writes = $true; Confirms = $false; Impact = 'Low' } }
    if (-not $op.Writes) { return $true }
    $answered = $Given.ContainsKey('confirm')
    $impact = if ($op.Confirms -and $answered) { 'Medium' } else { $op.Impact }
    # A cmdlet has one ConfirmImpact, whichever operation it runs, so one that would ask by its own
    # is asked about whatever the cmdlet's: at Low, every ConfirmImpact asks.
    if ($ConfirmPreference -ne 'None' -and $ConfirmPreference -le $impact) { $ConfirmPreference = 'Low' }
    # A function run with -WhatIf tells what it calls by a variable in its own scope, which a
    # module's functions do not see: read from there, or its dry run would write here.
    if (-not $Bound.ContainsKey('WhatIf') -and $Cmdlet.SessionState.PSVariable.GetValue('WhatIfPreference')) {
        $WhatIfPreference = $true
    }
    $asked = if ($Target) { $Cmdlet.ShouldProcess($Target, $op.Title) } else { $Cmdlet.ShouldProcess($op.Title) }
    if ($asked -and $op.Confirms -and -not $answered) { $Given['confirm'] = $true }
    $asked
}

# What a generated cmdlet does: its parameters as the operation's, by the table's names; whether
# it goes ahead; then the operation.
function Invoke-LumennaAssist($Cmdlet, [string] $Operation, $Bound) {
    $op = $script:Operations[$Operation]
    $given = @{}
    foreach ($name in $op.Names.Keys) {
        if (-not $Bound.ContainsKey($name)) { continue }
        Set-LumennaArgument $given $op.Names[$name] $Bound[$name]
    }
    $target = if ($op.Target -and $Bound.ContainsKey($op.Target)) { [string] $Bound[$op.Target] } else { $null }
    if (-not (Test-LumennaGoAhead $Cmdlet $Operation $given $target $Bound)) { return }
    $record = Invoke-LumennaRequest -Cmdlet $Cmdlet -Method assist -Params @{ operation = $Operation; args = $given } `
        -ProfileDirectory (Resolve-LumennaProfile $Cmdlet.SessionState.Path $Bound['Profile']) -ErrorId "Lumenna.$Operation" -Target $target
    if ($record) { Write-LumennaRecord $Cmdlet $record }
}

# Completes a quick-add line, a filter, a project's or a label's name through the server's
# `complete`, as one types: the whole argument offered again with the completion in place,
# quoted for PowerShell. Nothing at all when `lum` cannot say.
function Complete-LumennaArgument {
    param([string] $Kind, $CommandName, $ParameterName, [string] $WordToComplete, $CommandAst, $FakeBoundParameters)
    try {
        $typed = $WordToComplete
        if ($typed -match "^['`"]") { $typed = $typed.Substring(1) }
        if ($typed.Length -and $typed -match "['`"]$") { $typed = $typed.Substring(0, $typed.Length - 1) }
        $typed = $typed -replace "''", "'"
        $given = if ($FakeBoundParameters -and $FakeBoundParameters.Contains('Profile')) { $FakeBoundParameters['Profile'] } else { $null }
        $profileDirectory = Resolve-LumennaProfile $ExecutionContext.SessionState.Path $given
        $reply = Invoke-LumennaRpc -Method complete -Params @{ kind = $Kind; text = $typed } -ProfileDirectory $profileDirectory
        if (-not $reply -or $reply.PSObject.Properties['error']) { return }
        $found = $reply.result
        # The span is in UTF-8 bytes.
        $utf8 = New-Object System.Text.UTF8Encoding $false
        $bytes = $utf8.GetBytes($typed)
        $start = [Math]::Min([int] $found.start, $bytes.Length)
        $end = [Math]::Min([int] $found.end, $bytes.Length)
        $before = $utf8.GetString($bytes, 0, $start)
        $after = $utf8.GetString($bytes, $end, $bytes.Length - $end)
        foreach ($candidate in @($found.candidates)) {
            $whole = $before + $candidate.text + $after
            $text = if ($whole -match '^[\w.-]+$') { $whole } else { "'" + $whole.Replace("'", "''") + "'" }
            New-Object System.Management.Automation.CompletionResult $text, $candidate.text, 'ParameterValue', $candidate.label
        }
    } catch {
        # Completion that fails offers nothing, rather than an error at every keystroke.
    }
}

function Get-LumennaOperation {
    <#
    .SYNOPSIS
    Every operation an assistant can do, with the cmdlet that runs it here.

    .DESCRIPTION
    The core's assistant table, as `lum assist --list` writes it: each operation's id, its name,
    what it does, its category, whether it writes, removes something or asks first, and what it
    takes; with the cmdlet in this module that runs it. Siri, Gemini and `lum mcp` offer the same
    operations.

    .PARAMETER Name
    Only the operations whose id or cmdlet matches this, wildcards allowed.

    .LINK
    Invoke-LumennaOperation
    #>
    [CmdletBinding()]
    param(
        [Parameter(Position = 0)]
        [SupportsWildcards()]
        [string] $Name = '*'
    )
    $table = Invoke-LumennaRequest -Cmdlet $PSCmdlet -Method 'assist.list' -ErrorId 'Lumenna.List' `
        -ProfileDirectory (Resolve-LumennaProfile $PSCmdlet.SessionState.Path $null)
    foreach ($op in @($table.operations)) {
        $cmdlet = $null
        if ($script:Operations.Contains($op.id)) {
            $known = $script:Operations[$op.id]
            $cmdlet = if ($known.Switch) { "$($known.Cmdlet) -$($known.Switch)" } else { $known.Cmdlet }
        }
        if ($op.id -notlike $Name -and $cmdlet -notlike $Name) { continue }
        $op | Add-Member -NotePropertyName cmdlet -NotePropertyValue $cmdlet
        $op.PSObject.TypeNames.Insert(0, 'Lumenna.Operation')
        $op
    }
}

function Invoke-LumennaOperation {
    <#
    .SYNOPSIS
    Runs an operation of the assistant table by its id, with its parameters by the table's names.

    .DESCRIPTION
    What each of this module's cmdlets does, for an operation by its id: the parameters are the
    table's own names (`Get-LumennaOperation` lists them), and the record comes back as the
    cmdlets' do. What writes takes -WhatIf and -Confirm, as they do, and an operation that erases
    permanently asks first, unless confirm = $true is among its arguments or -Confirm:$false is
    given.

    .PARAMETER Operation
    The operation's id, such as list_tasks.

    .PARAMETER Arguments
    Its parameters, by the table's names: @{ query = '@calls' }.

    .PARAMETER Profile
    The profile directory to use, instead of $env:LUMENNA_PROFILE or the platform's own.

    .EXAMPLE
    Invoke-LumennaOperation list_tasks @{ query = 'overdue' }

    .LINK
    Get-LumennaOperation
    #>
    [CmdletBinding(SupportsShouldProcess = $true, ConfirmImpact = 'Low')]
    param(
        [Parameter(Mandatory = $true, Position = 0)]
        [string] $Operation,

        [Parameter(Position = 1)]
        [hashtable] $Arguments = @{},

        [Parameter()]
        [string] $Profile
    )
    $given = @{}
    foreach ($name in $Arguments.Keys) { Set-LumennaArgument $given $name $Arguments[$name] }
    $known = $script:Operations[$Operation]
    $target = if ($known -and $known.Target) { [string] $given[$known.Names[$known.Target]] } else { $null }
    if (-not (Test-LumennaGoAhead $PSCmdlet $Operation $given $target $PSBoundParameters)) { return }
    $record = Invoke-LumennaRequest -Cmdlet $PSCmdlet -Method assist -Params @{ operation = $Operation; args = $given } `
        -ProfileDirectory (Resolve-LumennaProfile $PSCmdlet.SessionState.Path $Profile) -ErrorId "Lumenna.$Operation" -Target $Operation
    if ($record) { Write-LumennaRecord $PSCmdlet $record }
}

# The completers, registered here so that each runs in the module and can reach its functions,
# which a scriptblock in a parameter's attribute cannot.
$completer = {
    param($commandName, $parameterName, $wordToComplete, $commandAst, $fakeBoundParameters)
    $kind = $script:Completed["$commandName/$parameterName"]
    if ($kind) { Complete-LumennaArgument $kind $commandName $parameterName $wordToComplete $commandAst $fakeBoundParameters }
}
foreach ($key in $script:Completed.Keys) {
    $command, $parameter = $key -split '/'
    Register-ArgumentCompleter -CommandName $command -ParameterName $parameter -ScriptBlock $completer
}
Register-ArgumentCompleter -CommandName Invoke-LumennaOperation -ParameterName Operation -ScriptBlock {
    param($commandName, $parameterName, $wordToComplete)
    foreach ($id in $script:Operations.Keys) {
        if ($id -like "$wordToComplete*") {
            New-Object System.Management.Automation.CompletionResult $id, $id, 'ParameterValue', $script:Operations[$id].Title
        }
    }
}

Export-ModuleMember -Function (@($script:Operations.Values | ForEach-Object { $_.Cmdlet } | Select-Object -Unique) + 'Get-LumennaOperation', 'Invoke-LumennaOperation')
