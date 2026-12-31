# Written by Write-Operations.ps1 from the assistant table (RPC's `assist.list`) and the
# module's naming of it (Cmdlets.psd1). Do not edit this: run that script again, which the
# Pester tests check was done.

# Each operation, by its id: its cmdlet, what it does to the store, and its parameters' names
# here against the table's.
$script:Operations = [ordered]@{
    'list_tasks' = @{ Cmdlet = 'Get-LumennaTask'; Switch = $null; Title = 'List Tasks'; Writes = $false; Confirms = $false; Impact = 'None'; Target = $null; Names = @{ 'Filter' = 'query' } }
    'search_tasks' = @{ Cmdlet = 'Search-LumennaTask'; Switch = $null; Title = 'Search Tasks'; Writes = $false; Confirms = $false; Impact = 'None'; Target = 'Text'; Names = @{ 'Text' = 'text' } }
    'show_task' = @{ Cmdlet = 'Get-LumennaTaskDetail'; Switch = $null; Title = 'Show a Task'; Writes = $false; Confirms = $false; Impact = 'None'; Target = 'Id'; Names = @{ 'Id' = 'id' } }
    'day' = @{ Cmdlet = 'Get-LumennaDay'; Switch = $null; Title = 'Show the Day'; Writes = $false; Confirms = $false; Impact = 'None'; Target = $null; Names = @{ 'Date' = 'date' } }
    'list_upcoming' = @{ Cmdlet = 'Get-LumennaUpcoming'; Switch = $null; Title = 'Show What Is Coming Up'; Writes = $false; Confirms = $false; Impact = 'None'; Target = $null; Names = @{} }
    'list_period' = @{ Cmdlet = 'Get-LumennaPeriod'; Switch = $null; Title = 'Show a Week, Month, Quarter or Year'; Writes = $false; Confirms = $false; Impact = 'None'; Target = $null; Names = @{ 'Period' = 'period'; 'Date' = 'date' } }
    'list_blocks' = @{ Cmdlet = 'Get-LumennaBlock'; Switch = $null; Title = 'List Blocks'; Writes = $false; Confirms = $false; Impact = 'None'; Target = $null; Names = @{} }
    'list_projects' = @{ Cmdlet = 'Get-LumennaProject'; Switch = $null; Title = 'List Projects'; Writes = $false; Confirms = $false; Impact = 'None'; Target = $null; Names = @{} }
    'list_sections' = @{ Cmdlet = 'Get-LumennaSection'; Switch = $null; Title = 'List a Project''s Sections'; Writes = $false; Confirms = $false; Impact = 'None'; Target = 'Project'; Names = @{ 'Project' = 'project' } }
    'list_labels' = @{ Cmdlet = 'Get-LumennaLabel'; Switch = $null; Title = 'List Labels'; Writes = $false; Confirms = $false; Impact = 'None'; Target = $null; Names = @{} }
    'list_filters' = @{ Cmdlet = 'Get-LumennaFilter'; Switch = $null; Title = 'List Saved Filters'; Writes = $false; Confirms = $false; Impact = 'None'; Target = $null; Names = @{} }
    'list_calendars' = @{ Cmdlet = 'Get-LumennaCalendar'; Switch = $null; Title = 'List Calendars'; Writes = $false; Confirms = $false; Impact = 'None'; Target = $null; Names = @{} }
    'list_calendar_events' = @{ Cmdlet = 'Get-LumennaCalendarEvent'; Switch = $null; Title = 'List a Calendar''s Events'; Writes = $false; Confirms = $false; Impact = 'None'; Target = 'Calendar'; Names = @{ 'Calendar' = 'calendar' } }
    'list_templates' = @{ Cmdlet = 'Get-LumennaTemplate'; Switch = $null; Title = 'List Templates'; Writes = $false; Confirms = $false; Impact = 'None'; Target = $null; Names = @{} }
    'list_reminders' = @{ Cmdlet = 'Get-LumennaReminder'; Switch = $null; Title = 'List Reminders'; Writes = $false; Confirms = $false; Impact = 'None'; Target = 'Task'; Names = @{ 'Task' = 'task'; 'Block' = 'block' } }
    'what_should_i_work_on' = @{ Cmdlet = 'Get-LumennaChoice'; Switch = $null; Title = 'What Should I Work On?'; Writes = $false; Confirms = $false; Impact = 'None'; Target = $null; Names = @{} }
    'propose_replan' = @{ Cmdlet = 'Get-LumennaReplan'; Switch = $null; Title = 'Propose a Replan of Today'; Writes = $false; Confirms = $false; Impact = 'None'; Target = $null; Names = @{} }
    'timer' = @{ Cmdlet = 'Get-LumennaTimer'; Switch = $null; Title = 'Show the Timer'; Writes = $false; Confirms = $false; Impact = 'None'; Target = $null; Names = @{} }
    'report' = @{ Cmdlet = 'Get-LumennaTimeReport'; Switch = $null; Title = 'Show the Time Report'; Writes = $false; Confirms = $false; Impact = 'None'; Target = $null; Names = @{} }
    'look_ahead' = @{ Cmdlet = 'Get-LumennaForecast'; Switch = $null; Title = 'Look Ahead'; Writes = $false; Confirms = $false; Impact = 'None'; Target = $null; Names = @{} }
    'propose_day_plan' = @{ Cmdlet = 'Get-LumennaDayPlan'; Switch = $null; Title = 'Propose a Plan for a Day'; Writes = $false; Confirms = $false; Impact = 'None'; Target = $null; Names = @{ 'Date' = 'date' } }
    'add_task' = @{ Cmdlet = 'Add-LumennaTask'; Switch = $null; Title = 'Add a Task'; Writes = $true; Confirms = $false; Impact = 'Low'; Target = 'Text'; Names = @{ 'Text' = 'text' } }
    'edit_task' = @{ Cmdlet = 'Set-LumennaTask'; Switch = $null; Title = 'Edit a Task'; Writes = $true; Confirms = $false; Impact = 'Low'; Target = 'Id'; Names = @{ 'Id' = 'id'; 'Title' = 'title'; 'Due' = 'due'; 'Repeat' = 'repeat'; 'Priority' = 'priority'; 'Estimate' = 'estimate'; 'Sittings' = 'sittings'; 'Start' = 'start'; 'Deadline' = 'deadline'; 'Energy' = 'energy'; 'Emoji' = 'emoji'; 'Fields' = 'fields'; 'Notes' = 'notes'; 'Project' = 'project'; 'Labels' = 'labels' } }
    'complete_task' = @{ Cmdlet = 'Complete-LumennaTask'; Switch = $null; Title = 'Complete a Task'; Writes = $true; Confirms = $false; Impact = 'Low'; Target = 'Id'; Names = @{ 'Id' = 'id' } }
    'uncomplete_task' = @{ Cmdlet = 'Undo-LumennaTaskCompletion'; Switch = $null; Title = 'Mark a Task Not Done'; Writes = $true; Confirms = $false; Impact = 'Low'; Target = 'Id'; Names = @{ 'Id' = 'id' } }
    'trash_task' = @{ Cmdlet = 'Remove-LumennaTask'; Switch = $null; Title = 'Move a Task to the Trash'; Writes = $true; Confirms = $false; Impact = 'Medium'; Target = 'Id'; Names = @{ 'Id' = 'id' } }
    'erase_task_permanently' = @{ Cmdlet = 'Remove-LumennaTask'; Switch = 'Permanently'; Title = 'Erase a Task Permanently'; Writes = $true; Confirms = $true; Impact = 'High'; Target = 'Id'; Names = @{ 'Id' = 'id' } }
    'erase_everything_deleted' = @{ Cmdlet = 'Clear-LumennaTrash'; Switch = $null; Title = 'Erase Everything Deleted'; Writes = $true; Confirms = $true; Impact = 'High'; Target = $null; Names = @{} }
    'restore_task' = @{ Cmdlet = 'Restore-LumennaTask'; Switch = $null; Title = 'Restore a Task'; Writes = $true; Confirms = $false; Impact = 'Low'; Target = 'Id'; Names = @{ 'Id' = 'id' } }
    'move_task' = @{ Cmdlet = 'Move-LumennaTask'; Switch = $null; Title = 'Move a Task'; Writes = $true; Confirms = $false; Impact = 'Low'; Target = 'Id'; Names = @{ 'Id' = 'id'; 'Parent' = 'parent'; 'Project' = 'project'; 'Top' = 'top'; 'Section' = 'section' } }
    'duplicate' = @{ Cmdlet = 'Copy-LumennaItem'; Switch = $null; Title = 'Duplicate a Task, Project or Block'; Writes = $true; Confirms = $false; Impact = 'Low'; Target = 'Task'; Names = @{ 'Task' = 'task'; 'Project' = 'project'; 'Block' = 'block'; 'Date' = 'date' } }
    'new_from_template' = @{ Cmdlet = 'New-LumennaItemFromTemplate'; Switch = $null; Title = 'New from Template'; Writes = $true; Confirms = $false; Impact = 'Low'; Target = 'Template'; Names = @{ 'Template' = 'template'; 'Date' = 'date'; 'Project' = 'project' } }
    'save_template' = @{ Cmdlet = 'Save-LumennaTemplate'; Switch = $null; Title = 'Save as a Template'; Writes = $true; Confirms = $false; Impact = 'Low'; Target = 'Task'; Names = @{ 'Task' = 'task'; 'Project' = 'project'; 'Block' = 'block'; 'Date' = 'date'; 'Name' = 'name'; 'Replace' = 'replace' } }
    'rename_template' = @{ Cmdlet = 'Rename-LumennaTemplate'; Switch = $null; Title = 'Rename a Template'; Writes = $true; Confirms = $false; Impact = 'Low'; Target = 'Template'; Names = @{ 'Template' = 'template'; 'Name' = 'name' } }
    'delete_template' = @{ Cmdlet = 'Remove-LumennaTemplate'; Switch = $null; Title = 'Delete a Template'; Writes = $true; Confirms = $false; Impact = 'Medium'; Target = 'Template'; Names = @{ 'Template' = 'template' } }
    'show_calendar' = @{ Cmdlet = 'Set-LumennaCalendar'; Switch = $null; Title = 'Show or Hide a Calendar'; Writes = $true; Confirms = $false; Impact = 'Low'; Target = 'Calendar'; Names = @{ 'Calendar' = 'calendar'; 'Shown' = 'shown' } }
    'show_calendars' = @{ Cmdlet = 'Show-LumennaCalendarSet'; Switch = $null; Title = 'Show a Set of Calendars'; Writes = $true; Confirms = $false; Impact = 'Low'; Target = $null; Names = @{ 'Set' = 'set' } }
    'add_section' = @{ Cmdlet = 'Add-LumennaSection'; Switch = $null; Title = 'Add a Section'; Writes = $true; Confirms = $false; Impact = 'Low'; Target = 'Project'; Names = @{ 'Project' = 'project'; 'Name' = 'name' } }
    'edit_project' = @{ Cmdlet = 'Set-LumennaProject'; Switch = $null; Title = 'Edit a Project'; Writes = $true; Confirms = $false; Impact = 'Low'; Target = 'Project'; Names = @{ 'Project' = 'project'; 'Name' = 'name'; 'Colour' = 'colour'; 'Emoji' = 'emoji'; 'Fields' = 'fields' } }
    'add_reminder' = @{ Cmdlet = 'Add-LumennaReminder'; Switch = $null; Title = 'Add a Reminder'; Writes = $true; Confirms = $false; Impact = 'Low'; Target = 'Task'; Names = @{ 'When' = 'when'; 'Task' = 'task'; 'Block' = 'block' } }
    'edit_reminder' = @{ Cmdlet = 'Set-LumennaReminder'; Switch = $null; Title = 'Change a Reminder'; Writes = $true; Confirms = $false; Impact = 'Low'; Target = 'Reminder'; Names = @{ 'Reminder' = 'reminder'; 'When' = 'when'; 'Devices' = 'devices' } }
    'remove_reminder' = @{ Cmdlet = 'Remove-LumennaReminder'; Switch = $null; Title = 'Remove a Reminder'; Writes = $true; Confirms = $false; Impact = 'Medium'; Target = 'Reminder'; Names = @{ 'Reminder' = 'reminder' } }
    'edit_block' = @{ Cmdlet = 'Set-LumennaBlock'; Switch = $null; Title = 'Edit a Block'; Writes = $true; Confirms = $false; Impact = 'Low'; Target = 'Block'; Names = @{ 'Block' = 'block'; 'Title' = 'title'; 'At' = 'at'; 'Minutes' = 'minutes'; 'Days' = 'days'; 'Location' = 'location'; 'TravelMinutes' = 'travel_minutes'; 'Link' = 'link'; 'Date' = 'date'; 'EveryDay' = 'every_day'; 'Colour' = 'colour'; 'Emoji' = 'emoji'; 'Fields' = 'fields' } }
    'cancel_block_day' = @{ Cmdlet = 'Skip-LumennaBlockDay'; Switch = $null; Title = 'Cancel a Day of a Block'; Writes = $true; Confirms = $false; Impact = 'Low'; Target = 'Block'; Names = @{ 'Block' = 'block'; 'Date' = 'date' } }
    'restore_block_day' = @{ Cmdlet = 'Restore-LumennaBlockDay'; Switch = $null; Title = 'Bring Back a Day of a Block'; Writes = $true; Confirms = $false; Impact = 'Low'; Target = 'Block'; Names = @{ 'Block' = 'block'; 'Date' = 'date' } }
    'assign' = @{ Cmdlet = 'Add-LumennaSitting'; Switch = $null; Title = 'Put a Task in a Block'; Writes = $true; Confirms = $false; Impact = 'Low'; Target = 'Task'; Names = @{ 'Task' = 'task'; 'Block' = 'block'; 'Date' = 'date'; 'Minutes' = 'minutes' } }
    'unassign' = @{ Cmdlet = 'Remove-LumennaSitting'; Switch = $null; Title = 'Take a Task out of a Block'; Writes = $true; Confirms = $false; Impact = 'Medium'; Target = 'Sitting'; Names = @{ 'Sitting' = 'assignment' } }
    'start_timer' = @{ Cmdlet = 'Start-LumennaTimer'; Switch = $null; Title = 'Start a Timer'; Writes = $true; Confirms = $false; Impact = 'Low'; Target = 'Sitting'; Names = @{ 'Sitting' = 'assignment' } }
    'pause_timer' = @{ Cmdlet = 'Suspend-LumennaTimer'; Switch = $null; Title = 'Pause a Timer'; Writes = $true; Confirms = $false; Impact = 'Low'; Target = 'Sitting'; Names = @{ 'Sitting' = 'assignment' } }
    'stop_timer' = @{ Cmdlet = 'Stop-LumennaTimer'; Switch = $null; Title = 'Stop a Timer'; Writes = $true; Confirms = $false; Impact = 'Low'; Target = 'Sitting'; Names = @{ 'Sitting' = 'assignment'; 'Minutes' = 'minutes' } }
    'toggle_timer' = @{ Cmdlet = 'Switch-LumennaTimer'; Switch = $null; Title = 'Start or Stop the Timer'; Writes = $true; Confirms = $false; Impact = 'Low'; Target = $null; Names = @{} }
    'start_on' = @{ Cmdlet = 'Start-LumennaChoice'; Switch = $null; Title = 'Start on a Choice'; Writes = $true; Confirms = $false; Impact = 'Low'; Target = 'Choice'; Names = @{ 'Choice' = 'choice' } }
    'apply_replan' = @{ Cmdlet = 'Approve-LumennaReplan'; Switch = $null; Title = 'Apply a Replan'; Writes = $true; Confirms = $false; Impact = 'Low'; Target = 'Proposal'; Names = @{ 'Proposal' = 'proposal'; 'Accepted' = 'accepted' } }
    'apply_day_plan' = @{ Cmdlet = 'Approve-LumennaDayPlan'; Switch = $null; Title = 'Apply a Day Plan'; Writes = $true; Confirms = $false; Impact = 'Low'; Target = 'Proposal'; Names = @{ 'Proposal' = 'proposal'; 'Accepted' = 'accepted' } }
    'check_in_energy' = @{ Cmdlet = 'Set-LumennaEnergy'; Switch = $null; Title = 'Say How Your Energy Is Today'; Writes = $true; Confirms = $false; Impact = 'Low'; Target = $null; Names = @{ 'Level' = 'level' } }
    'review' = @{ Cmdlet = 'Get-LumennaReview'; Switch = $null; Title = 'Show the Review'; Writes = $false; Confirms = $false; Impact = 'None'; Target = $null; Names = @{} }
    'mark_reviewed' = @{ Cmdlet = 'Complete-LumennaProjectReview'; Switch = $null; Title = 'Mark a Project Reviewed'; Writes = $true; Confirms = $false; Impact = 'Low'; Target = 'Project'; Names = @{ 'Project' = 'project' } }
    'review_every' = @{ Cmdlet = 'Set-LumennaProjectReview'; Switch = $null; Title = 'Set How Often a Project Is Reviewed'; Writes = $true; Confirms = $false; Impact = 'Low'; Target = 'Project'; Names = @{ 'Project' = 'project'; 'Every' = 'every' } }
    'reconsider_task' = @{ Cmdlet = 'Resolve-LumennaTask'; Switch = $null; Title = 'Answer the Planner''s Question About a Task'; Writes = $true; Confirms = $false; Impact = 'Medium'; Target = 'Id'; Names = @{ 'Id' = 'id'; 'Answer' = 'answer' } }
    'undo' = @{ Cmdlet = 'Undo-LumennaChange'; Switch = $null; Title = 'Undo'; Writes = $true; Confirms = $false; Impact = 'Low'; Target = $null; Names = @{} }
    'redo' = @{ Cmdlet = 'Redo-LumennaChange'; Switch = $null; Title = 'Redo'; Writes = $true; Confirms = $false; Impact = 'Low'; Target = $null; Names = @{} }
}

# What `lum complete` completes, by cmdlet and parameter: registered by the module, whose own
# functions a completer in a parameter's attribute could not call.
$script:Completed = [ordered]@{
    'Get-LumennaTask/Filter' = 'filter'
    'Get-LumennaSection/Project' = 'project'
    'Get-LumennaCalendarEvent/Calendar' = 'calendar'
    'Add-LumennaTask/Text' = 'line'
    'Set-LumennaTask/Project' = 'project'
    'Set-LumennaTask/Labels' = 'label'
    'Move-LumennaTask/Project' = 'project'
    'Copy-LumennaItem/Project' = 'project'
    'New-LumennaItemFromTemplate/Project' = 'project'
    'Save-LumennaTemplate/Project' = 'project'
    'Set-LumennaCalendar/Calendar' = 'calendar'
    'Add-LumennaSection/Project' = 'project'
    'Set-LumennaProject/Project' = 'project'
    'Complete-LumennaProjectReview/Project' = 'project'
    'Set-LumennaProjectReview/Project' = 'project'
}

function Get-LumennaTask {
    <#
    .SYNOPSIS
    List Tasks

    .DESCRIPTION
    Lists tasks: by default every open task, most urgent first, subtasks under their task; or those a filter admits.

    .PARAMETER Filter
    A filter in Lumenna's filter language, such as `overdue`, `today & #Work`, `@calls`, `#Work & /Errands` (a section), `p1`, `energy: low`, `client=Acme` (a field of the person's own), or `search: words`; empty for every open task.

    .PARAMETER Profile
    The profile directory to use, instead of $env:LUMENNA_PROFILE or the platform's own.

    .NOTES
    Get-LumennaTask is the assistant operation list_tasks (lum assist list_tasks), also found by: tasks, to do, overdue, due.

    .LINK
    Get-LumennaOperation
    #>
    [CmdletBinding()]
    param(
        [Parameter(Position = 0)]
        [Alias('Query')]
        [string]
        $Filter,

        [Parameter()]
        [string]
        $Profile
    )

    process {
        Invoke-LumennaAssist $PSCmdlet 'list_tasks' $PSBoundParameters
    }
}

function Search-LumennaTask {
    <#
    .SYNOPSIS
    Search Tasks

    .DESCRIPTION
    Searches task titles and notes for words.

    .PARAMETER Text
    Words to search titles and notes for.

    .PARAMETER Profile
    The profile directory to use, instead of $env:LUMENNA_PROFILE or the platform's own.

    .NOTES
    Search-LumennaTask is the assistant operation search_tasks (lum assist search_tasks), also found by: find, search.

    .LINK
    Get-LumennaOperation
    #>
    [CmdletBinding()]
    param(
        [Parameter(Mandatory = $true, Position = 0)]
        [string]
        $Text,

        [Parameter()]
        [string]
        $Profile
    )

    process {
        Invoke-LumennaAssist $PSCmdlet 'search_tasks' $PSBoundParameters
    }
}

function Get-LumennaTaskDetail {
    <#
    .SYNOPSIS
    Show a Task

    .DESCRIPTION
    One task whole: its fields, states, subtasks, what it waits for, its sittings and its history.

    .PARAMETER Id
    The task's identifier: a whole UUID, or a prefix that names one task.

    .PARAMETER Profile
    The profile directory to use, instead of $env:LUMENNA_PROFILE or the platform's own.

    .NOTES
    Get-LumennaTaskDetail is the assistant operation show_task (lum assist show_task), also found by: details, notes.

    .LINK
    Get-LumennaOperation
    #>
    [CmdletBinding()]
    param(
        [Parameter(Mandatory = $true, Position = 0, ValueFromPipelineByPropertyName = $true)]
        [string]
        $Id,

        [Parameter()]
        [string]
        $Profile
    )

    process {
        Invoke-LumennaAssist $PSCmdlet 'show_task' $PSBoundParameters
    }
}

function Get-LumennaDay {
    <#
    .SYNOPSIS
    Show the Day

    .DESCRIPTION
    A day as it is lived: its blocks in time order, each with the tasks in it (its sittings), the free time between them, and where now falls.

    .PARAMETER Date
    The day, as a person says it ("tomorrow", "friday", "2026-11-03"); today if left out.

    .PARAMETER Profile
    The profile directory to use, instead of $env:LUMENNA_PROFILE or the platform's own.

    .NOTES
    Get-LumennaDay is the assistant operation day (lum assist day), also found by: today, schedule, agenda, blocks, plan.

    .LINK
    Get-LumennaOperation
    #>
    [CmdletBinding()]
    param(
        [Parameter(Position = 0)]
        [string]
        $Date,

        [Parameter()]
        [string]
        $Profile
    )

    process {
        Invoke-LumennaAssist $PSCmdlet 'day' $PSBoundParameters
    }
}

function Get-LumennaUpcoming {
    <#
    .SYNOPSIS
    Show What Is Coming Up

    .DESCRIPTION
    The days ahead at once, today first: each day's blocks in time order, then the tasks due, starting or with their deadline that day.

    .PARAMETER Profile
    The profile directory to use, instead of $env:LUMENNA_PROFILE or the platform's own.

    .NOTES
    Get-LumennaUpcoming is the assistant operation list_upcoming (lum assist list_upcoming), also found by: upcoming, this week, coming up, ahead, forecast.

    .LINK
    Get-LumennaOperation
    #>
    [CmdletBinding()]
    param(
        [Parameter()]
        [string]
        $Profile
    )

    process {
        Invoke-LumennaAssist $PSCmdlet 'list_upcoming' $PSBoundParameters
    }
}

function Get-LumennaPeriod {
    <#
    .SYNOPSIS
    Show a Week, Month, Quarter or Year

    .DESCRIPTION
    A week, a month, a quarter or a year, a row to each of its days, weeks or months, each with how many blocks and tasks it holds.

    .PARAMETER Period
    `week`, `month`, `quarter` or `year`; the one the person has Weeks and Months open on if left out.

    .PARAMETER Date
    A day in it, as a person says it ("tomorrow", "friday", "2026-11-03"); today if left out.

    .PARAMETER Profile
    The profile directory to use, instead of $env:LUMENNA_PROFILE or the platform's own.

    .NOTES
    Get-LumennaPeriod is the assistant operation list_period (lum assist list_period), also found by: week, month, quarter, year, calendar, how busy.

    .LINK
    Get-LumennaOperation
    #>
    [CmdletBinding()]
    param(
        [Parameter(Position = 0)]
        [string]
        $Period,

        [Parameter()]
        [string]
        $Date,

        [Parameter()]
        [string]
        $Profile
    )

    process {
        Invoke-LumennaAssist $PSCmdlet 'list_period' $PSBoundParameters
    }
}

function Get-LumennaBlock {
    <#
    .SYNOPSIS
    List Blocks

    .DESCRIPTION
    Every time block, each with when it happens and how often.

    .PARAMETER Profile
    The profile directory to use, instead of $env:LUMENNA_PROFILE or the platform's own.

    .NOTES
    Get-LumennaBlock is the assistant operation list_blocks (lum assist list_blocks), also found by: blocks, routine, schedule.

    .LINK
    Get-LumennaOperation
    #>
    [CmdletBinding()]
    param(
        [Parameter()]
        [string]
        $Profile
    )

    process {
        Invoke-LumennaAssist $PSCmdlet 'list_blocks' $PSBoundParameters
    }
}

function Get-LumennaProject {
    <#
    .SYNOPSIS
    List Projects

    .DESCRIPTION
    Every project, its subprojects under it.

    .PARAMETER Profile
    The profile directory to use, instead of $env:LUMENNA_PROFILE or the platform's own.

    .NOTES
    Get-LumennaProject is the assistant operation list_projects (lum assist list_projects), also found by: projects.

    .LINK
    Get-LumennaOperation
    #>
    [CmdletBinding()]
    param(
        [Parameter()]
        [string]
        $Profile
    )

    process {
        Invoke-LumennaAssist $PSCmdlet 'list_projects' $PSBoundParameters
    }
}

function Get-LumennaSection {
    <#
    .SYNOPSIS
    List a Project's Sections

    .DESCRIPTION
    A project's sections, the headings its tasks sit under, in order, each with how many open tasks it holds.

    .PARAMETER Project
    The project, by name.

    .PARAMETER Profile
    The profile directory to use, instead of $env:LUMENNA_PROFILE or the platform's own.

    .NOTES
    Get-LumennaSection is the assistant operation list_sections (lum assist list_sections), also found by: sections, headings.

    .LINK
    Get-LumennaOperation
    #>
    [CmdletBinding()]
    param(
        [Parameter(Mandatory = $true, Position = 0)]
        [string]
        $Project,

        [Parameter()]
        [string]
        $Profile
    )

    process {
        Invoke-LumennaAssist $PSCmdlet 'list_sections' $PSBoundParameters
    }
}

function Get-LumennaLabel {
    <#
    .SYNOPSIS
    List Labels

    .DESCRIPTION
    Every label.

    .PARAMETER Profile
    The profile directory to use, instead of $env:LUMENNA_PROFILE or the platform's own.

    .NOTES
    Get-LumennaLabel is the assistant operation list_labels (lum assist list_labels), also found by: labels, tags.

    .LINK
    Get-LumennaOperation
    #>
    [CmdletBinding()]
    param(
        [Parameter()]
        [string]
        $Profile
    )

    process {
        Invoke-LumennaAssist $PSCmdlet 'list_labels' $PSBoundParameters
    }
}

function Get-LumennaFilter {
    <#
    .SYNOPSIS
    List Saved Filters

    .DESCRIPTION
    Every saved filter, with its query.

    .PARAMETER Profile
    The profile directory to use, instead of $env:LUMENNA_PROFILE or the platform's own.

    .NOTES
    Get-LumennaFilter is the assistant operation list_filters (lum assist list_filters), also found by: filters, views.

    .LINK
    Get-LumennaOperation
    #>
    [CmdletBinding()]
    param(
        [Parameter()]
        [string]
        $Profile
    )

    process {
        Invoke-LumennaAssist $PSCmdlet 'list_filters' $PSBoundParameters
    }
}

function Get-LumennaCalendar {
    <#
    .SYNOPSIS
    List Calendars

    .DESCRIPTION
    Every calendar the person follows, each with whether it is shown, the sets it is in and when it was last read.

    .PARAMETER Profile
    The profile directory to use, instead of $env:LUMENNA_PROFILE or the platform's own.

    .NOTES
    Get-LumennaCalendar is the assistant operation list_calendars (lum assist list_calendars), also found by: calendars, subscriptions, feeds.

    .LINK
    Get-LumennaOperation
    #>
    [CmdletBinding()]
    param(
        [Parameter()]
        [string]
        $Profile
    )

    process {
        Invoke-LumennaAssist $PSCmdlet 'list_calendars' $PSBoundParameters
    }
}

function Get-LumennaCalendarEvent {
    <#
    .SYNOPSIS
    List a Calendar's Events

    .DESCRIPTION
    What is coming in a calendar the person follows, soonest first: each event at the next day it happens, and the tasks it gave that are not done.

    .PARAMETER Calendar
    The calendar's name, as list_calendars has it.

    .PARAMETER Profile
    The profile directory to use, instead of $env:LUMENNA_PROFILE or the platform's own.

    .NOTES
    Get-LumennaCalendarEvent is the assistant operation list_calendar_events (lum assist list_calendar_events), also found by: calendar, events, meetings, assignments.

    .LINK
    Get-LumennaOperation
    #>
    [CmdletBinding()]
    param(
        [Parameter(Mandatory = $true, Position = 0)]
        [string]
        $Calendar,

        [Parameter()]
        [string]
        $Profile
    )

    process {
        Invoke-LumennaAssist $PSCmdlet 'list_calendar_events' $PSBoundParameters
    }
}

function Get-LumennaTemplate {
    <#
    .SYNOPSIS
    List Templates

    .DESCRIPTION
    Every template, each with whether it makes a task, a project or a block.

    .PARAMETER Profile
    The profile directory to use, instead of $env:LUMENNA_PROFILE or the platform's own.

    .NOTES
    Get-LumennaTemplate is the assistant operation list_templates (lum assist list_templates), also found by: templates, checklist, routine.

    .LINK
    Get-LumennaOperation
    #>
    [CmdletBinding()]
    param(
        [Parameter()]
        [string]
        $Profile
    )

    process {
        Invoke-LumennaAssist $PSCmdlet 'list_templates' $PSBoundParameters
    }
}

function Get-LumennaReminder {
    <#
    .SYNOPSIS
    List Reminders

    .DESCRIPTION
    The reminders a task or a block has, each with when it goes off and where: its own (`own`), or the defaults it takes from settings while it has none. With neither given, every reminder set on a task or a block itself.

    .PARAMETER Task
    The task's identifier, for a task's reminders. Give this or `block`, not both.

    .PARAMETER Block
    The block's identifier, for a block's reminders, which are every day's. Give this or `task`, not both.

    .PARAMETER Profile
    The profile directory to use, instead of $env:LUMENNA_PROFILE or the platform's own.

    .NOTES
    Get-LumennaReminder is the assistant operation list_reminders (lum assist list_reminders), also found by: reminders, alerts, notifications.

    .LINK
    Get-LumennaOperation
    #>
    [CmdletBinding()]
    param(
        [Parameter(Position = 0, ValueFromPipelineByPropertyName = $true)]
        [Alias('Id')]
        [string]
        $Task,

        [Parameter()]
        [string]
        $Block,

        [Parameter()]
        [string]
        $Profile
    )

    process {
        Invoke-LumennaAssist $PSCmdlet 'list_reminders' $PSBoundParameters
    }
}

function Get-LumennaChoice {
    <#
    .SYNOPSIS
    What Should I Work On?

    .DESCRIPTION
    What to work on now, ranked, each choice with the reason it is offered: in a block under way its own unfinished sittings, then its suggestions; in free time, what fits before the next block. Starting on one is Start-LumennaChoice.

    .PARAMETER Profile
    The profile directory to use, instead of $env:LUMENNA_PROFILE or the platform's own.

    .NOTES
    Get-LumennaChoice is the assistant operation what_should_i_work_on (lum assist what_should_i_work_on), also found by: next, focus, now, suggest.

    .LINK
    Get-LumennaOperation
    #>
    [CmdletBinding()]
    param(
        [Parameter()]
        [string]
        $Profile
    )

    process {
        Invoke-LumennaAssist $PSCmdlet 'what_should_i_work_on' $PSBoundParameters
    }
}

function Get-LumennaReplan {
    <#
    .SYNOPSIS
    Propose a Replan of Today

    .DESCRIPTION
    Proposes how to replan the rest of today, when the day has slipped: every change as a whole sentence. Nothing changes until Approve-LumennaReplan is given the ones the person accepted; say them to the person first.

    .PARAMETER Profile
    The profile directory to use, instead of $env:LUMENNA_PROFILE or the platform's own.

    .NOTES
    Get-LumennaReplan is the assistant operation propose_replan (lum assist propose_replan), also found by: replan, behind, reschedule, running late.

    .LINK
    Get-LumennaOperation
    #>
    [CmdletBinding()]
    param(
        [Parameter()]
        [string]
        $Profile
    )

    process {
        Invoke-LumennaAssist $PSCmdlet 'propose_replan' $PSBoundParameters
    }
}

function Get-LumennaTimer {
    <#
    .SYNOPSIS
    Show the Timer

    .DESCRIPTION
    What the timer is doing now: running, on which task, how long so far and how much of the sitting's planned length is left; else what Switch-LumennaTimer would start, or why nothing would.

    .PARAMETER Profile
    The profile directory to use, instead of $env:LUMENNA_PROFILE or the platform's own.

    .NOTES
    Get-LumennaTimer is the assistant operation timer (lum assist timer), also found by: timer, running, how long, tracking, time left, countdown.

    .LINK
    Get-LumennaOperation
    #>
    [CmdletBinding()]
    param(
        [Parameter()]
        [string]
        $Profile
    )

    process {
        Invoke-LumennaAssist $PSCmdlet 'timer' $PSBoundParameters
    }
}

function Get-LumennaTimeReport {
    <#
    .SYNOPSIS
    Show the Time Report

    .DESCRIPTION
    What every sitting logged over the last four weeks, summed by week, by project and by label, each with the estimates of the tasks worked beside it.

    .PARAMETER Profile
    The profile directory to use, instead of $env:LUMENNA_PROFILE or the platform's own.

    .NOTES
    Get-LumennaTimeReport is the assistant operation report (lum assist report), also found by: report, time spent, logged, hours, productivity, estimates.

    .LINK
    Get-LumennaOperation
    #>
    [CmdletBinding()]
    param(
        [Parameter()]
        [string]
        $Profile
    )

    process {
        Invoke-LumennaAssist $PSCmdlet 'report' $PSBoundParameters
    }
}

function Get-LumennaForecast {
    <#
    .SYNOPSIS
    Look Ahead

    .DESCRIPTION
    How full today and the next four weeks are (hours booked in blocks, hours free, hours of tasks due), which tasks would be late, and when each project and each task with subtasks would be done with the blocks as they are, with what holds it back. A forecast, only told: nothing is planned or changed.

    .PARAMETER Profile
    The profile directory to use, instead of $env:LUMENNA_PROFILE or the platform's own.

    .NOTES
    Get-LumennaForecast is the assistant operation look_ahead (lum assist look_ahead), also found by: forecast, workload, how full, when would it be done, late, briefing.

    .LINK
    Get-LumennaOperation
    #>
    [CmdletBinding()]
    param(
        [Parameter()]
        [string]
        $Profile
    )

    process {
        Invoke-LumennaAssist $PSCmdlet 'look_ahead' $PSBoundParameters
    }
}

function Get-LumennaDayPlan {
    <#
    .SYNOPSIS
    Propose a Plan for a Day

    .DESCRIPTION
    Proposes which tasks to put in each of a day's work blocks still to come, each with why. Nothing changes until Approve-LumennaDayPlan is given the sittings the person accepted.

    .PARAMETER Date
    The day, as a person says it ("tomorrow", "friday", "2026-11-03"); today if left out.

    .PARAMETER Profile
    The profile directory to use, instead of $env:LUMENNA_PROFILE or the platform's own.

    .NOTES
    Get-LumennaDayPlan is the assistant operation propose_day_plan (lum assist propose_day_plan), also found by: plan the day, fill, schedule.

    .LINK
    Get-LumennaOperation
    #>
    [CmdletBinding()]
    param(
        [Parameter(Position = 0)]
        [string]
        $Date,

        [Parameter()]
        [string]
        $Profile
    )

    process {
        Invoke-LumennaAssist $PSCmdlet 'propose_day_plan' $PSBoundParameters
    }
}

function Add-LumennaTask {
    <#
    .SYNOPSIS
    Add a Task

    .DESCRIPTION
    Adds a task (or, from a line starting with `block`, a time block) from one quick-add line, and says how it read it.

    .PARAMETER Text
    A quick-add line, read as a person's would be: the title, then any of a due date or time ("tomorrow at 3pm", "every weekday"), a priority (p1 to p4), labels (@calls), a project (#Work, #"Home Office") and a section of it (/Errands), an estimate (~30m), how long a sitting of it is ("3h in 45m sittings"), when it may be begun ("from monday", or "someday"), the day it must be done by ("by friday"), a field of the person's own (client=Acme), and after a `//` standing alone its notes, each further `//` a new line of them. A line starting with `block` makes a time block instead ("block Deep work 9-11am weekdays"). The answer says how it was read.

    .PARAMETER Profile
    The profile directory to use, instead of $env:LUMENNA_PROFILE or the platform's own.

    .NOTES
    Add-LumennaTask is the assistant operation add_task (lum assist add_task), also found by: new, create, remember, capture, remind.

    .LINK
    Get-LumennaOperation
    #>
    [CmdletBinding(SupportsShouldProcess = $true, ConfirmImpact = 'Low')]
    param(
        [Parameter(Mandatory = $true, Position = 0)]
        [string]
        $Text,

        [Parameter()]
        [string]
        $Profile
    )

    process {
        Invoke-LumennaAssist $PSCmdlet 'add_task' $PSBoundParameters
    }
}

function Set-LumennaTask {
    <#
    .SYNOPSIS
    Edit a Task

    .DESCRIPTION
    Changes a task's fields: only those given.

    .PARAMETER Id
    The task's identifier: a whole UUID, or a prefix that names one task.

    .PARAMETER Title
    A new title.

    .PARAMETER Due
    A date phrase ("next monday", "in 3 days at 9am"), or `none` to clear it.

    .PARAMETER Repeat
    A repetition ("every monday", "every! 2 weeks"), or `none` to stop it repeating.

    .PARAMETER Priority
    1 to 4, where 1 is highest.

    .PARAMETER Estimate
    How long it should take ("45m", "1h30m"), or `none`.

    .PARAMETER Sittings
    How long one sitting of it is ("45m"), for work better done in pieces: planning gives it a sitting at a time. `none` to plan it whole.

    .PARAMETER Start
    When it may be begun, as a person says a day ("next monday"): until then it is left out of the lists and the planner. `someday` keeps it until it is given a date; `none` starts it now.

    .PARAMETER Deadline
    The day it must be done by ("friday"), or `none`.

    .PARAMETER Energy
    What it takes of the person's energy: `low`, `medium` or `high`, or `none` for not rated. Planning puts demanding work in their best hours and plans less on a day they are low.

    .PARAMETER Emoji
    One emoji to draw beside its title ("🎯"), never read aloud, or `none` to take it off.

    .PARAMETER Fields
    Fields of the person's own to give or change, each its name and what it says, "Client=Acme"; with nothing after the =, it is taken off.

    .PARAMETER Notes
    Its notes, whole.

    .PARAMETER Project
    The project to move it to, by name.

    .PARAMETER Labels
    Its labels, all of them, by name.

    .PARAMETER Profile
    The profile directory to use, instead of $env:LUMENNA_PROFILE or the platform's own.

    .NOTES
    Set-LumennaTask is the assistant operation edit_task (lum assist edit_task), also found by: change, rename, reschedule, due date.

    .LINK
    Get-LumennaOperation
    #>
    [CmdletBinding(SupportsShouldProcess = $true, ConfirmImpact = 'Low')]
    param(
        [Parameter(Mandatory = $true, Position = 0, ValueFromPipelineByPropertyName = $true)]
        [string]
        $Id,

        [Parameter()]
        [string]
        $Title,

        [Parameter()]
        [string]
        $Due,

        [Parameter()]
        [string]
        $Repeat,

        [Parameter()]
        [ValidateRange(1, 4)] [int]
        $Priority,

        [Parameter()]
        [string]
        $Estimate,

        [Parameter()]
        [string]
        $Sittings,

        [Parameter()]
        [string]
        $Start,

        [Parameter()]
        [string]
        $Deadline,

        [Parameter()]
        [string]
        $Energy,

        [Parameter()]
        [string]
        $Emoji,

        [Parameter()]
        [string[]]
        $Fields,

        [Parameter()]
        [string]
        $Notes,

        [Parameter()]
        [string]
        $Project,

        [Parameter()]
        [string[]]
        $Labels,

        [Parameter()]
        [string]
        $Profile
    )

    process {
        Invoke-LumennaAssist $PSCmdlet 'edit_task' $PSBoundParameters
    }
}

function Complete-LumennaTask {
    <#
    .SYNOPSIS
    Complete a Task

    .DESCRIPTION
    Marks a task done. A repeating one moves on to its next date.

    .PARAMETER Id
    The task's identifier: a whole UUID, or a prefix that names one task.

    .PARAMETER Profile
    The profile directory to use, instead of $env:LUMENNA_PROFILE or the platform's own.

    .NOTES
    Complete-LumennaTask is the assistant operation complete_task (lum assist complete_task), also found by: done, finish, check off, tick.

    .LINK
    Get-LumennaOperation
    #>
    [CmdletBinding(SupportsShouldProcess = $true, ConfirmImpact = 'Low')]
    param(
        [Parameter(Mandatory = $true, Position = 0, ValueFromPipelineByPropertyName = $true)]
        [string]
        $Id,

        [Parameter()]
        [string]
        $Profile
    )

    process {
        Invoke-LumennaAssist $PSCmdlet 'complete_task' $PSBoundParameters
    }
}

function Undo-LumennaTaskCompletion {
    <#
    .SYNOPSIS
    Mark a Task Not Done

    .DESCRIPTION
    Marks a done task not done.

    .PARAMETER Id
    The task's identifier: a whole UUID, or a prefix that names one task.

    .PARAMETER Profile
    The profile directory to use, instead of $env:LUMENNA_PROFILE or the platform's own.

    .NOTES
    Undo-LumennaTaskCompletion is the assistant operation uncomplete_task (lum assist uncomplete_task), also found by: undone, reopen.

    .LINK
    Get-LumennaOperation
    #>
    [CmdletBinding(SupportsShouldProcess = $true, ConfirmImpact = 'Low')]
    param(
        [Parameter(Mandatory = $true, Position = 0, ValueFromPipelineByPropertyName = $true)]
        [string]
        $Id,

        [Parameter()]
        [string]
        $Profile
    )

    process {
        Invoke-LumennaAssist $PSCmdlet 'uncomplete_task' $PSBoundParameters
    }
}

function Remove-LumennaTask {
    <#
    .SYNOPSIS
    Move a Task to the Trash; with -Permanently, Erase a task permanently

    .DESCRIPTION
    Moves a task to the trash, from which Restore-LumennaTask brings it back.

    With -Permanently: Erases a task in the trash permanently: from the history every device keeps, and with it the history of everything deleted before. Nothing can undo it, so without `confirm` it answers with the question to ask the person first.

    .PARAMETER Id
    The task's identifier: a whole UUID, or a prefix that names one task.

    .PARAMETER Permanently
    Runs Erase a Task Permanently instead of Move a Task to the Trash.

    .PARAMETER Profile
    The profile directory to use, instead of $env:LUMENNA_PROFILE or the platform's own.

    .NOTES
    Remove-LumennaTask is the assistant operation trash_task (lum assist trash_task), also found by: delete, remove, trash.
    Remove-LumennaTask -Permanently is the assistant operation erase_task_permanently (lum assist erase_task_permanently), also found by: erase, permanently, forever.

    .LINK
    Get-LumennaOperation
    #>
    [CmdletBinding(DefaultParameterSetName = 'trash_task', SupportsShouldProcess = $true, ConfirmImpact = 'Medium')]
    param(
        [Parameter(ParameterSetName = 'trash_task', Mandatory = $true, Position = 0, ValueFromPipelineByPropertyName = $true)]
        [Parameter(ParameterSetName = 'erase_task_permanently', Mandatory = $true, Position = 0, ValueFromPipelineByPropertyName = $true)]
        [string]
        $Id,

        [Parameter(ParameterSetName = 'erase_task_permanently', Mandatory = $true)]
        [switch]
        $Permanently,

        [Parameter()]
        [string]
        $Profile
    )

    process {
        $operation = 'trash_task'
        if ($Permanently) { $operation = 'erase_task_permanently' }
        Invoke-LumennaAssist $PSCmdlet $operation $PSBoundParameters
    }
}

function Clear-LumennaTrash {
    <#
    .SYNOPSIS
    Erase Everything Deleted

    .DESCRIPTION
    Erases everything deleted permanently: every task in the trash, and the history of everything ever deleted, on every device. Nothing can undo it, so without `confirm` it answers with the question to ask the person first.

    .PARAMETER Profile
    The profile directory to use, instead of $env:LUMENNA_PROFILE or the platform's own.

    .NOTES
    Clear-LumennaTrash is the assistant operation erase_everything_deleted (lum assist erase_everything_deleted), also found by: erase, empty the trash, permanently.

    .LINK
    Get-LumennaOperation
    #>
    [CmdletBinding(SupportsShouldProcess = $true, ConfirmImpact = 'High')]
    param(
        [Parameter()]
        [string]
        $Profile
    )

    process {
        Invoke-LumennaAssist $PSCmdlet 'erase_everything_deleted' $PSBoundParameters
    }
}

function Restore-LumennaTask {
    <#
    .SYNOPSIS
    Restore a Task

    .DESCRIPTION
    Brings a task back from the trash.

    .PARAMETER Id
    The task's identifier: a whole UUID, or a prefix that names one task.

    .PARAMETER Profile
    The profile directory to use, instead of $env:LUMENNA_PROFILE or the platform's own.

    .NOTES
    Restore-LumennaTask is the assistant operation restore_task (lum assist restore_task), also found by: undelete, bring back, restore.

    .LINK
    Get-LumennaOperation
    #>
    [CmdletBinding(SupportsShouldProcess = $true, ConfirmImpact = 'Low')]
    param(
        [Parameter(Mandatory = $true, Position = 0, ValueFromPipelineByPropertyName = $true)]
        [string]
        $Id,

        [Parameter()]
        [string]
        $Profile
    )

    process {
        Invoke-LumennaAssist $PSCmdlet 'restore_task' $PSBoundParameters
    }
}

function Move-LumennaTask {
    <#
    .SYNOPSIS
    Move a Task

    .DESCRIPTION
    Makes a task a subtask of another, moves it to a project or under a section of one, or makes it a task of its own.

    .PARAMETER Id
    The task's identifier: a whole UUID, or a prefix that names one task.

    .PARAMETER Parent
    A task to make it a subtask of, by identifier.

    .PARAMETER Project
    A project to move it to, by name.

    .PARAMETER Top
    True to make it a task of its own again, under no other.

    .PARAMETER Section
    A section of its project to put it under, by name (Project/Section for another project's), or `none` to take it out of the one it is under.

    .PARAMETER Profile
    The profile directory to use, instead of $env:LUMENNA_PROFILE or the platform's own.

    .NOTES
    Move-LumennaTask is the assistant operation move_task (lum assist move_task), also found by: subtask, project, move.

    .LINK
    Get-LumennaOperation
    #>
    [CmdletBinding(SupportsShouldProcess = $true, ConfirmImpact = 'Low')]
    param(
        [Parameter(Mandatory = $true, Position = 0, ValueFromPipelineByPropertyName = $true)]
        [string]
        $Id,

        [Parameter()]
        [string]
        $Parent,

        [Parameter()]
        [string]
        $Project,

        [Parameter()]
        [switch]
        $Top,

        [Parameter()]
        [string]
        $Section,

        [Parameter()]
        [string]
        $Profile
    )

    process {
        Invoke-LumennaAssist $PSCmdlet 'move_task' $PSBoundParameters
    }
}

function Copy-LumennaItem {
    <#
    .SYNOPSIS
    Duplicate a Task, Project or Block

    .DESCRIPTION
    Copies a task with its subtasks, a project with its sections, tasks and the projects inside it, or a block, right after the original. Nothing in the copy is done or worked on.

    .PARAMETER Task
    A task, by identifier. Give one of a task, a project and a block.

    .PARAMETER Project
    A project, by name. Give one of a task, a project and a block.

    .PARAMETER Block
    A block, by identifier. Give one of a task, a project and a block.

    .PARAMETER Date
    Of a block, the one day to copy, as a block of its own that happens once; every day still to come if left out.

    .PARAMETER Profile
    The profile directory to use, instead of $env:LUMENNA_PROFILE or the platform's own.

    .NOTES
    Copy-LumennaItem is the assistant operation duplicate (lum assist duplicate), also found by: copy, duplicate, again.

    .LINK
    Get-LumennaOperation
    #>
    [CmdletBinding(SupportsShouldProcess = $true, ConfirmImpact = 'Low')]
    param(
        [Parameter(Position = 0, ValueFromPipelineByPropertyName = $true)]
        [Alias('Id')]
        [string]
        $Task,

        [Parameter()]
        [string]
        $Project,

        [Parameter()]
        [string]
        $Block,

        [Parameter()]
        [string]
        $Date,

        [Parameter()]
        [string]
        $Profile
    )

    process {
        Invoke-LumennaAssist $PSCmdlet 'duplicate' $PSBoundParameters
    }
}

function New-LumennaItemFromTemplate {
    <#
    .SYNOPSIS
    New from Template

    .DESCRIPTION
    Makes what a template holds: a task with its subtasks, a project with everything in it, or a block.

    .PARAMETER Template
    The template's name, as list_templates has it.

    .PARAMETER Date
    The day the first thing in it is for; everything after keeps its distance from that. Today if left out.

    .PARAMETER Project
    The project what it makes goes in; where it was saved from if left out.

    .PARAMETER Profile
    The profile directory to use, instead of $env:LUMENNA_PROFILE or the platform's own.

    .NOTES
    New-LumennaItemFromTemplate is the assistant operation new_from_template (lum assist new_from_template), also found by: template, new, checklist, routine.

    .LINK
    Get-LumennaOperation
    #>
    [CmdletBinding(SupportsShouldProcess = $true, ConfirmImpact = 'Low')]
    param(
        [Parameter(Mandatory = $true, Position = 0)]
        [string]
        $Template,

        [Parameter()]
        [string]
        $Date,

        [Parameter()]
        [string]
        $Project,

        [Parameter()]
        [string]
        $Profile
    )

    process {
        Invoke-LumennaAssist $PSCmdlet 'new_from_template' $PSBoundParameters
    }
}

function Save-LumennaTemplate {
    <#
    .SYNOPSIS
    Save as a Template

    .DESCRIPTION
    Saves a task with its subtasks, a project with everything in it, or a block as a template, to make again on other days.

    .PARAMETER Task
    A task, by identifier. Give one of a task, a project and a block.

    .PARAMETER Project
    A project, by name. Give one of a task, a project and a block.

    .PARAMETER Block
    A block, by identifier. Give one of a task, a project and a block.

    .PARAMETER Date
    Of a block, the one day to save, as a block that happens once; the whole of it if left out.

    .PARAMETER Name
    What to call the template; the task's, project's or block's own name if left out.

    .PARAMETER Replace
    Whether to replace a template of that name; one there is refused otherwise. Ask the person first.

    .PARAMETER Profile
    The profile directory to use, instead of $env:LUMENNA_PROFILE or the platform's own.

    .NOTES
    Save-LumennaTemplate is the assistant operation save_template (lum assist save_template), also found by: template, save, reuse.

    .LINK
    Get-LumennaOperation
    #>
    [CmdletBinding(SupportsShouldProcess = $true, ConfirmImpact = 'Low')]
    param(
        [Parameter(Position = 0, ValueFromPipelineByPropertyName = $true)]
        [Alias('Id')]
        [string]
        $Task,

        [Parameter()]
        [string]
        $Project,

        [Parameter()]
        [string]
        $Block,

        [Parameter()]
        [string]
        $Date,

        [Parameter()]
        [string]
        $Name,

        [Parameter()]
        [switch]
        $Replace,

        [Parameter()]
        [string]
        $Profile
    )

    process {
        Invoke-LumennaAssist $PSCmdlet 'save_template' $PSBoundParameters
    }
}

function Rename-LumennaTemplate {
    <#
    .SYNOPSIS
    Rename a Template

    .DESCRIPTION
    Gives a template another name.

    .PARAMETER Template
    The template's name, as list_templates has it.

    .PARAMETER Name
    The new name, one no other template has.

    .PARAMETER Profile
    The profile directory to use, instead of $env:LUMENNA_PROFILE or the platform's own.

    .NOTES
    Rename-LumennaTemplate is the assistant operation rename_template (lum assist rename_template), also found by: template, rename, name.

    .LINK
    Get-LumennaOperation
    #>
    [CmdletBinding(SupportsShouldProcess = $true, ConfirmImpact = 'Low')]
    param(
        [Parameter(Mandatory = $true, Position = 0)]
        [string]
        $Template,

        [Parameter(Mandatory = $true, Position = 1)]
        [string]
        $Name,

        [Parameter()]
        [string]
        $Profile
    )

    process {
        Invoke-LumennaAssist $PSCmdlet 'rename_template' $PSBoundParameters
    }
}

function Remove-LumennaTemplate {
    <#
    .SYNOPSIS
    Delete a Template

    .DESCRIPTION
    Deletes a template. What was made from it stays.

    .PARAMETER Template
    The template's name, as list_templates has it.

    .PARAMETER Profile
    The profile directory to use, instead of $env:LUMENNA_PROFILE or the platform's own.

    .NOTES
    Remove-LumennaTemplate is the assistant operation delete_template (lum assist delete_template), also found by: template, delete, remove.

    .LINK
    Get-LumennaOperation
    #>
    [CmdletBinding(SupportsShouldProcess = $true, ConfirmImpact = 'Medium')]
    param(
        [Parameter(Mandatory = $true, Position = 0)]
        [string]
        $Template,

        [Parameter()]
        [string]
        $Profile
    )

    process {
        Invoke-LumennaAssist $PSCmdlet 'delete_template' $PSBoundParameters
    }
}

function Set-LumennaCalendar {
    <#
    .SYNOPSIS
    Show or Hide a Calendar

    .DESCRIPTION
    Shows a calendar's events, or hides them everywhere, on every device. It is followed either way.

    .PARAMETER Calendar
    The calendar's name, as list_calendars has it.

    .PARAMETER Shown
    True to show its events, false to leave them out of the day, the plans and the reminders.

    .PARAMETER Profile
    The profile directory to use, instead of $env:LUMENNA_PROFILE or the platform's own.

    .NOTES
    Set-LumennaCalendar is the assistant operation show_calendar (lum assist show_calendar), also found by: calendar, hide, show.

    .LINK
    Get-LumennaOperation
    #>
    [CmdletBinding(SupportsShouldProcess = $true, ConfirmImpact = 'Low')]
    param(
        [Parameter(Mandatory = $true, Position = 0)]
        [string]
        $Calendar,

        [Parameter(Mandatory = $true)]
        [switch]
        $Shown,

        [Parameter()]
        [string]
        $Profile
    )

    process {
        Invoke-LumennaAssist $PSCmdlet 'show_calendar' $PSBoundParameters
    }
}

function Show-LumennaCalendarSet {
    <#
    .SYNOPSIS
    Show a Set of Calendars

    .DESCRIPTION
    Shows the calendars of one set and hides the rest, or shows every calendar.

    .PARAMETER Set
    The set's name, as list_calendars has it. Left out, every calendar is shown.

    .PARAMETER Profile
    The profile directory to use, instead of $env:LUMENNA_PROFILE or the platform's own.

    .NOTES
    Show-LumennaCalendarSet is the assistant operation show_calendars (lum assist show_calendars), also found by: calendars, set, only, focus.

    .LINK
    Get-LumennaOperation
    #>
    [CmdletBinding(SupportsShouldProcess = $true, ConfirmImpact = 'Low')]
    param(
        [Parameter(Position = 0)]
        [string]
        $Set,

        [Parameter()]
        [string]
        $Profile
    )

    process {
        Invoke-LumennaAssist $PSCmdlet 'show_calendars' $PSBoundParameters
    }
}

function Add-LumennaSection {
    <#
    .SYNOPSIS
    Add a Section

    .DESCRIPTION
    Adds a section to a project, after its others: a heading its tasks can sit under.

    .PARAMETER Project
    The project, by name.

    .PARAMETER Name
    The section's name.

    .PARAMETER Profile
    The profile directory to use, instead of $env:LUMENNA_PROFILE or the platform's own.

    .NOTES
    Add-LumennaSection is the assistant operation add_section (lum assist add_section), also found by: section, heading, new.

    .LINK
    Get-LumennaOperation
    #>
    [CmdletBinding(SupportsShouldProcess = $true, ConfirmImpact = 'Low')]
    param(
        [Parameter(Mandatory = $true, Position = 0)]
        [string]
        $Project,

        [Parameter(Mandatory = $true, Position = 1)]
        [string]
        $Name,

        [Parameter()]
        [string]
        $Profile
    )

    process {
        Invoke-LumennaAssist $PSCmdlet 'add_section' $PSBoundParameters
    }
}

function Set-LumennaProject {
    <#
    .SYNOPSIS
    Edit a Project

    .DESCRIPTION
    Changes a project's name, colour, emoji or fields of the person's own: only those given.

    .PARAMETER Project
    The project, by name.

    .PARAMETER Name
    A new name.

    .PARAMETER Colour
    A colour of Lumenna's palette, by name ("teal", "red"), or `none` to take it away. It is drawn beside the name, never in place of it.

    .PARAMETER Emoji
    One emoji to draw beside its name ("📚"), never read aloud, or `none` to take it off.

    .PARAMETER Fields
    Fields of the person's own to give or change, each its name and what it says, "Client=Acme"; with nothing after the =, it is taken off.

    .PARAMETER Profile
    The profile directory to use, instead of $env:LUMENNA_PROFILE or the platform's own.

    .NOTES
    Set-LumennaProject is the assistant operation edit_project (lum assist edit_project), also found by: rename, colour, color, emoji, project.

    .LINK
    Get-LumennaOperation
    #>
    [CmdletBinding(SupportsShouldProcess = $true, ConfirmImpact = 'Low')]
    param(
        [Parameter(Mandatory = $true, Position = 0)]
        [string]
        $Project,

        [Parameter()]
        [string]
        $Name,

        [Parameter()]
        [string]
        $Colour,

        [Parameter()]
        [string]
        $Emoji,

        [Parameter()]
        [string[]]
        $Fields,

        [Parameter()]
        [string]
        $Profile
    )

    process {
        Invoke-LumennaAssist $PSCmdlet 'edit_project' $PSBoundParameters
    }
}

function Add-LumennaReminder {
    <#
    .SYNOPSIS
    Add a Reminder

    .DESCRIPTION
    Gives a task or a block a reminder of its own. The first it has replaces the defaults it took from settings.

    .PARAMETER When
    When it goes off: counted from a task's due time ("30m before", "at due", "1h after") or a block's start or end ("5m before start", "at end"), or a day and a time ("tomorrow at 9am"), the only kind for a task with no due date.

    .PARAMETER Task
    The task's identifier, for a task's reminders. Give this or `block`, not both.

    .PARAMETER Block
    The block's identifier, for a block's reminders, which are every day's. Give this or `task`, not both.

    .PARAMETER Profile
    The profile directory to use, instead of $env:LUMENNA_PROFILE or the platform's own.

    .NOTES
    Add-LumennaReminder is the assistant operation add_reminder (lum assist add_reminder), also found by: remind, alert, notify, reminder.

    .LINK
    Get-LumennaOperation
    #>
    [CmdletBinding(SupportsShouldProcess = $true, ConfirmImpact = 'Low')]
    param(
        [Parameter(Mandatory = $true, Position = 0)]
        [string]
        $When,

        [Parameter(ValueFromPipelineByPropertyName = $true)]
        [Alias('Id')]
        [string]
        $Task,

        [Parameter()]
        [string]
        $Block,

        [Parameter()]
        [string]
        $Profile
    )

    process {
        Invoke-LumennaAssist $PSCmdlet 'add_reminder' $PSBoundParameters
    }
}

function Set-LumennaReminder {
    <#
    .SYNOPSIS
    Change a Reminder

    .DESCRIPTION
    Changes when one of a task's or a block's own reminders goes off, which of the person's devices it goes off on, or both: only what is given. A default is not changed for one task or block alone: it is changed in settings, or a reminder added in the defaults' place.

    .PARAMETER Reminder
    The identifier of a task's or a block's own reminder, whole, as Get-LumennaReminder gives it.

    .PARAMETER When
    When it goes off instead, as Add-LumennaReminder takes it: "1h before", "at end", "tomorrow at 9am".

    .PARAMETER Devices
    `all` for every device, `only` and a device's name for that one alone, or `except` and a device's name for every other.

    .PARAMETER Profile
    The profile directory to use, instead of $env:LUMENNA_PROFILE or the platform's own.

    .NOTES
    Set-LumennaReminder is the assistant operation edit_reminder (lum assist edit_reminder), also found by: reminder, time, earlier, later, device, only on.

    .LINK
    Get-LumennaOperation
    #>
    [CmdletBinding(SupportsShouldProcess = $true, ConfirmImpact = 'Low')]
    param(
        [Parameter(Mandatory = $true, Position = 0, ValueFromPipelineByPropertyName = $true)]
        [Alias('Id')]
        [string]
        $Reminder,

        [Parameter()]
        [string]
        $When,

        [Parameter()]
        [string]
        $Devices,

        [Parameter()]
        [string]
        $Profile
    )

    process {
        Invoke-LumennaAssist $PSCmdlet 'edit_reminder' $PSBoundParameters
    }
}

function Remove-LumennaReminder {
    <#
    .SYNOPSIS
    Remove a Reminder

    .DESCRIPTION
    Removes one of a task's or a block's own reminders. With its last one gone it takes the defaults from settings again; a default is not removed from one task or block alone.

    .PARAMETER Reminder
    The identifier of a task's or a block's own reminder, whole, as Get-LumennaReminder gives it.

    .PARAMETER Profile
    The profile directory to use, instead of $env:LUMENNA_PROFILE or the platform's own.

    .NOTES
    Remove-LumennaReminder is the assistant operation remove_reminder (lum assist remove_reminder), also found by: reminder, stop reminding, delete.

    .LINK
    Get-LumennaOperation
    #>
    [CmdletBinding(SupportsShouldProcess = $true, ConfirmImpact = 'Medium')]
    param(
        [Parameter(Mandatory = $true, Position = 0, ValueFromPipelineByPropertyName = $true)]
        [Alias('Id')]
        [string]
        $Reminder,

        [Parameter()]
        [string]
        $Profile
    )

    process {
        Invoke-LumennaAssist $PSCmdlet 'remove_reminder' $PSBoundParameters
    }
}

function Set-LumennaBlock {
    <#
    .SYNOPSIS
    Edit a Block

    .DESCRIPTION
    Changes a block's title, start time, length, place, link, colour, emoji or fields of the person's own: only those given. For a block that repeats, all but its colour, its emoji, its fields and how many days it lasts need `date`, for that day alone, or `every_day`: ask the person which they mean. Those are always every day's.

    .PARAMETER Block
    The block's identifier, as the day or the list of blocks names it.

    .PARAMETER Title
    A new title.

    .PARAMETER At
    A new time to start, such as "9am" or "14:30".

    .PARAMETER Minutes
    How long it lasts, in minutes.

    .PARAMETER Days
    For a block with no time of day: how many days it lasts, 1 for an all-day block. 0 gives it back its time of day, as a new time to start does.

    .PARAMETER Location
    Where it is: a room, an address. `none` for nowhere.

    .PARAMETER TravelMinutes
    How long it takes to get there, as the person says: kept free before it, with a reminder when to leave. 0 for none.

    .PARAMETER Link
    The web address that joins a meeting, or a number to call (`tel:+15551234567`). `none` to take it off.

    .PARAMETER Date
    For a block that repeats: the one day that changes, the others staying as they are.

    .PARAMETER EveryDay
    For a block that repeats: true to change every day it happens.

    .PARAMETER Colour
    A colour of Lumenna's palette, by name ("teal", "red"), or `none` to take it away. It is drawn beside the name, never in place of it.

    .PARAMETER Emoji
    One emoji to draw beside its title ("☕"), never read aloud, or `none` to take it off.

    .PARAMETER Fields
    Fields of the person's own to give or change, each its name and what it says, "Client=Acme"; with nothing after the =, it is taken off.

    .PARAMETER Profile
    The profile directory to use, instead of $env:LUMENNA_PROFILE or the platform's own.

    .NOTES
    Set-LumennaBlock is the assistant operation edit_block (lum assist edit_block), also found by: rename, time, length, longer, shorter, all day, place, location, travel, link, meeting, colour, color, emoji, block.

    .LINK
    Get-LumennaOperation
    #>
    [CmdletBinding(SupportsShouldProcess = $true, ConfirmImpact = 'Low')]
    param(
        [Parameter(Mandatory = $true, Position = 0, ValueFromPipelineByPropertyName = $true)]
        [Alias('Id')]
        [string]
        $Block,

        [Parameter()]
        [string]
        $Title,

        [Parameter()]
        [string]
        $At,

        [Parameter()]
        [ValidateRange(0, 2147483647)] [int]
        $Minutes,

        [Parameter()]
        [ValidateRange(0, 2147483647)] [int]
        $Days,

        [Parameter()]
        [string]
        $Location,

        [Parameter()]
        [ValidateRange(0, 2147483647)] [int]
        $TravelMinutes,

        [Parameter()]
        [string]
        $Link,

        [Parameter()]
        [string]
        $Date,

        [Parameter()]
        [switch]
        $EveryDay,

        [Parameter()]
        [string]
        $Colour,

        [Parameter()]
        [string]
        $Emoji,

        [Parameter()]
        [string[]]
        $Fields,

        [Parameter()]
        [string]
        $Profile
    )

    process {
        Invoke-LumennaAssist $PSCmdlet 'edit_block' $PSBoundParameters
    }
}

function Skip-LumennaBlockDay {
    <#
    .SYNOPSIS
    Cancel a Day of a Block

    .DESCRIPTION
    Cancels one day of a block that repeats, every other day staying as it is. Restore-LumennaBlockDay brings it back.

    .PARAMETER Block
    The block's identifier, as the day or the list of blocks names it.

    .PARAMETER Date
    The day to cancel, as a person says it ("friday", "2026-11-03").

    .PARAMETER Profile
    The profile directory to use, instead of $env:LUMENNA_PROFILE or the platform's own.

    .NOTES
    Skip-LumennaBlockDay is the assistant operation cancel_block_day (lum assist cancel_block_day), also found by: cancel, skip, day off, block.

    .LINK
    Get-LumennaOperation
    #>
    [CmdletBinding(SupportsShouldProcess = $true, ConfirmImpact = 'Low')]
    param(
        [Parameter(Mandatory = $true, Position = 0, ValueFromPipelineByPropertyName = $true)]
        [Alias('Id')]
        [string]
        $Block,

        [Parameter(Mandatory = $true, Position = 1)]
        [string]
        $Date,

        [Parameter()]
        [string]
        $Profile
    )

    process {
        Invoke-LumennaAssist $PSCmdlet 'cancel_block_day' $PSBoundParameters
    }
}

function Restore-LumennaBlockDay {
    <#
    .SYNOPSIS
    Bring Back a Day of a Block

    .DESCRIPTION
    Puts one day of a block that repeats back as its other days are: a day cancelled (Get-LumennaDay lists those), or one whose title, time or length was changed alone.

    .PARAMETER Block
    The block's identifier, as the day or the list of blocks names it.

    .PARAMETER Date
    The day to bring back, as a person says it ("friday", "2026-11-03").

    .PARAMETER Profile
    The profile directory to use, instead of $env:LUMENNA_PROFILE or the platform's own.

    .NOTES
    Restore-LumennaBlockDay is the assistant operation restore_block_day (lum assist restore_block_day), also found by: restore, uncancel, bring back, block.

    .LINK
    Get-LumennaOperation
    #>
    [CmdletBinding(SupportsShouldProcess = $true, ConfirmImpact = 'Low')]
    param(
        [Parameter(Mandatory = $true, Position = 0, ValueFromPipelineByPropertyName = $true)]
        [Alias('Id')]
        [string]
        $Block,

        [Parameter(Mandatory = $true, Position = 1)]
        [string]
        $Date,

        [Parameter()]
        [string]
        $Profile
    )

    process {
        Invoke-LumennaAssist $PSCmdlet 'restore_block_day' $PSBoundParameters
    }
}

function Add-LumennaSitting {
    <#
    .SYNOPSIS
    Put a Task in a Block

    .DESCRIPTION
    Puts a task in a block, as a sitting: one session of work on it there.

    .PARAMETER Task
    The task's identifier.

    .PARAMETER Block
    The block's identifier, as the day lists it.

    .PARAMETER Date
    The day, for a block that repeats; the block's own day otherwise.

    .PARAMETER Minutes
    How long the sitting is planned to take, in minutes.

    .PARAMETER Profile
    The profile directory to use, instead of $env:LUMENNA_PROFILE or the platform's own.

    .NOTES
    Add-LumennaSitting is the assistant operation assign (lum assist assign), also found by: schedule, block, time block, plan.

    .LINK
    Get-LumennaOperation
    #>
    [CmdletBinding(SupportsShouldProcess = $true, ConfirmImpact = 'Low')]
    param(
        [Parameter(Mandatory = $true, Position = 0, ValueFromPipelineByPropertyName = $true)]
        [Alias('Id')]
        [string]
        $Task,

        [Parameter(Mandatory = $true, Position = 1)]
        [string]
        $Block,

        [Parameter()]
        [string]
        $Date,

        [Parameter()]
        [ValidateRange(0, 2147483647)] [int]
        $Minutes,

        [Parameter()]
        [string]
        $Profile
    )

    process {
        Invoke-LumennaAssist $PSCmdlet 'assign' $PSBoundParameters
    }
}

function Remove-LumennaSitting {
    <#
    .SYNOPSIS
    Take a Task out of a Block

    .DESCRIPTION
    Takes a sitting out of its block; the task itself stays.

    .PARAMETER Sitting
    The sitting's identifier: a task's place in a block, as the day lists it.

    .PARAMETER Profile
    The profile directory to use, instead of $env:LUMENNA_PROFILE or the platform's own.

    .NOTES
    Remove-LumennaSitting is the assistant operation unassign (lum assist unassign), also found by: unschedule, remove from block.

    .LINK
    Get-LumennaOperation
    #>
    [CmdletBinding(SupportsShouldProcess = $true, ConfirmImpact = 'Medium')]
    param(
        [Parameter(Mandatory = $true, Position = 0, ValueFromPipelineByPropertyName = $true)]
        [Alias('Id', 'Assignment')]
        [string]
        $Sitting,

        [Parameter()]
        [string]
        $Profile
    )

    process {
        Invoke-LumennaAssist $PSCmdlet 'unassign' $PSBoundParameters
    }
}

function Start-LumennaTimer {
    <#
    .SYNOPSIS
    Start a Timer

    .DESCRIPTION
    Starts, or resumes, a sitting's timer.

    .PARAMETER Sitting
    The sitting's identifier: a task's place in a block, as the day lists it.

    .PARAMETER Profile
    The profile directory to use, instead of $env:LUMENNA_PROFILE or the platform's own.

    .NOTES
    Start-LumennaTimer is the assistant operation start_timer (lum assist start_timer), also found by: start, begin, work on, resume.

    .LINK
    Get-LumennaOperation
    #>
    [CmdletBinding(SupportsShouldProcess = $true, ConfirmImpact = 'Low')]
    param(
        [Parameter(Mandatory = $true, Position = 0, ValueFromPipelineByPropertyName = $true)]
        [Alias('Id', 'Assignment')]
        [string]
        $Sitting,

        [Parameter()]
        [string]
        $Profile
    )

    process {
        Invoke-LumennaAssist $PSCmdlet 'start_timer' $PSBoundParameters
    }
}

function Suspend-LumennaTimer {
    <#
    .SYNOPSIS
    Pause a Timer

    .DESCRIPTION
    Pauses a sitting's timer, keeping what it has logged: the timer running, unless a sitting is named. Refused when none runs.

    .PARAMETER Sitting
    The sitting's identifier, as the day lists it; the sitting whose timer runs when left out.

    .PARAMETER Profile
    The profile directory to use, instead of $env:LUMENNA_PROFILE or the platform's own.

    .NOTES
    Suspend-LumennaTimer is the assistant operation pause_timer (lum assist pause_timer), also found by: pause, break.

    .LINK
    Get-LumennaOperation
    #>
    [CmdletBinding(SupportsShouldProcess = $true, ConfirmImpact = 'Low')]
    param(
        [Parameter(Position = 0, ValueFromPipelineByPropertyName = $true)]
        [Alias('Id', 'Assignment')]
        [string]
        $Sitting,

        [Parameter()]
        [string]
        $Profile
    )

    process {
        Invoke-LumennaAssist $PSCmdlet 'pause_timer' $PSBoundParameters
    }
}

function Stop-LumennaTimer {
    <#
    .SYNOPSIS
    Stop a Timer

    .DESCRIPTION
    Stops a sitting's timer and logs its time: the timer running, unless a sitting is named. Refused when none runs.

    .PARAMETER Sitting
    The sitting's identifier, as the day lists it; the sitting whose timer runs when left out.

    .PARAMETER Minutes
    The minutes to log instead of the timer's, when it ran on by mistake.

    .PARAMETER Profile
    The profile directory to use, instead of $env:LUMENNA_PROFILE or the platform's own.

    .NOTES
    Stop-LumennaTimer is the assistant operation stop_timer (lum assist stop_timer), also found by: stop, finish, log time.

    .LINK
    Get-LumennaOperation
    #>
    [CmdletBinding(SupportsShouldProcess = $true, ConfirmImpact = 'Low')]
    param(
        [Parameter(Position = 0, ValueFromPipelineByPropertyName = $true)]
        [Alias('Id', 'Assignment')]
        [string]
        $Sitting,

        [Parameter()]
        [ValidateRange(0, 2147483647)] [int]
        $Minutes,

        [Parameter()]
        [string]
        $Profile
    )

    process {
        Invoke-LumennaAssist $PSCmdlet 'stop_timer' $PSBoundParameters
    }
}

function Switch-LumennaTimer {
    <#
    .SYNOPSIS
    Start or Stop the Timer

    .DESCRIPTION
    Presses the timer's one control: stops the timer running, or with none running starts on the first of What Should I Work On?'s choices, its timer running. Get-LumennaTimer says first which it would do.

    .PARAMETER Profile
    The profile directory to use, instead of $env:LUMENNA_PROFILE or the platform's own.

    .NOTES
    Switch-LumennaTimer is the assistant operation toggle_timer (lum assist toggle_timer), also found by: timer, toggle, start, stop, track time.

    .LINK
    Get-LumennaOperation
    #>
    [CmdletBinding(SupportsShouldProcess = $true, ConfirmImpact = 'Low')]
    param(
        [Parameter()]
        [string]
        $Profile
    )

    process {
        Invoke-LumennaAssist $PSCmdlet 'toggle_timer' $PSBoundParameters
    }
}

function Start-LumennaChoice {
    <#
    .SYNOPSIS
    Start on a Choice

    .DESCRIPTION
    Starts on one of What Should I Work On?'s choices at once, its timer running: in the block under way, or in a block of its own in free time.

    .PARAMETER Choice
    The `id` of one of the choices What Should I Work On? offered.

    .PARAMETER Profile
    The profile directory to use, instead of $env:LUMENNA_PROFILE or the platform's own.

    .NOTES
    Start-LumennaChoice is the assistant operation start_on (lum assist start_on), also found by: start, work on, focus.

    .LINK
    Get-LumennaOperation
    #>
    [CmdletBinding(SupportsShouldProcess = $true, ConfirmImpact = 'Low')]
    param(
        [Parameter(Mandatory = $true, Position = 0, ValueFromPipelineByPropertyName = $true)]
        [Alias('Id')]
        [string]
        $Choice,

        [Parameter()]
        [string]
        $Profile
    )

    process {
        Invoke-LumennaAssist $PSCmdlet 'start_on' $PSBoundParameters
    }
}

function Approve-LumennaReplan {
    <#
    .SYNOPSIS
    Apply a Replan

    .DESCRIPTION
    Makes the replan changes the person accepted, as one change they can undo, and proposes again around what they turned down.

    .PARAMETER Proposal
    The proposal as Get-LumennaReplan returned it, whole.

    .PARAMETER Accepted
    Those of its `changes` the person accepted, each as it was proposed.

    .PARAMETER Profile
    The profile directory to use, instead of $env:LUMENNA_PROFILE or the platform's own.

    .NOTES
    Approve-LumennaReplan is the assistant operation apply_replan (lum assist apply_replan), also found by: replan, accept.

    .LINK
    Get-LumennaOperation
    #>
    [CmdletBinding(SupportsShouldProcess = $true, ConfirmImpact = 'Low')]
    param(
        [Parameter(Mandatory = $true, Position = 0, ValueFromPipeline = $true)]
        [psobject]
        $Proposal,

        [Parameter(Mandatory = $true, Position = 1)]
        [psobject[]]
        $Accepted,

        [Parameter()]
        [string]
        $Profile
    )

    process {
        Invoke-LumennaAssist $PSCmdlet 'apply_replan' $PSBoundParameters
    }
}

function Approve-LumennaDayPlan {
    <#
    .SYNOPSIS
    Apply a Day Plan

    .DESCRIPTION
    Puts the sittings the person accepted into their blocks, as one change they can undo, and plans again around what they turned down.

    .PARAMETER Proposal
    The proposal as Get-LumennaDayPlan returned it, whole.

    .PARAMETER Accepted
    Those of its `sittings` the person accepted, each as it was proposed.

    .PARAMETER Profile
    The profile directory to use, instead of $env:LUMENNA_PROFILE or the platform's own.

    .NOTES
    Approve-LumennaDayPlan is the assistant operation apply_day_plan (lum assist apply_day_plan), also found by: plan, accept.

    .LINK
    Get-LumennaOperation
    #>
    [CmdletBinding(SupportsShouldProcess = $true, ConfirmImpact = 'Low')]
    param(
        [Parameter(Mandatory = $true, Position = 0, ValueFromPipeline = $true)]
        [psobject]
        $Proposal,

        [Parameter(Mandatory = $true, Position = 1)]
        [psobject[]]
        $Accepted,

        [Parameter()]
        [string]
        $Profile
    )

    process {
        Invoke-LumennaAssist $PSCmdlet 'apply_day_plan' $PSBoundParameters
    }
}

function Set-LumennaEnergy {
    <#
    .SYNOPSIS
    Say How Your Energy Is Today

    .DESCRIPTION
    Says how the person's energy is today, which planning weighs for today alone: low plans less and leaves what takes the most for another day, high plans more. On a low day, Get-LumennaReplan then proposes a lighter rest of the day.

    .PARAMETER Level
    How the person says they are today: `low`, `usual` or `high`. Left out, says what they said today.

    .PARAMETER Profile
    The profile directory to use, instead of $env:LUMENNA_PROFILE or the platform's own.

    .NOTES
    Set-LumennaEnergy is the assistant operation check_in_energy (lum assist check_in_energy), also found by: energy, tired, low, check in, capacity, spoons, exhausted.

    .LINK
    Get-LumennaOperation
    #>
    [CmdletBinding(SupportsShouldProcess = $true, ConfirmImpact = 'Low')]
    param(
        [Parameter(Position = 0)]
        [string]
        $Level,

        [Parameter()]
        [string]
        $Profile
    )

    process {
        Invoke-LumennaAssist $PSCmdlet 'check_in_energy' $PSBoundParameters
    }
}

function Get-LumennaReview {
    <#
    .SYNOPSIS
    Show the Review

    .DESCRIPTION
    What is due for a second look: the projects due for review, each with when it was last reviewed and how often it is, then the tasks the planner asks about, each with its question in short. A task's whole question is its `asking` in Get-LumennaTaskDetail.

    .PARAMETER Profile
    The profile directory to use, instead of $env:LUMENNA_PROFILE or the platform's own.

    .NOTES
    Get-LumennaReview is the assistant operation review (lum assist review), also found by: review, weekly review, stale, put off, second look.

    .LINK
    Get-LumennaOperation
    #>
    [CmdletBinding()]
    param(
        [Parameter()]
        [string]
        $Profile
    )

    process {
        Invoke-LumennaAssist $PSCmdlet 'review' $PSBoundParameters
    }
}

function Complete-LumennaProjectReview {
    <#
    .SYNOPSIS
    Mark a Project Reviewed

    .DESCRIPTION
    Marks a project reviewed now: it leaves the review until its interval comes round.

    .PARAMETER Project
    The project, by name.

    .PARAMETER Profile
    The profile directory to use, instead of $env:LUMENNA_PROFILE or the platform's own.

    .NOTES
    Complete-LumennaProjectReview is the assistant operation mark_reviewed (lum assist mark_reviewed), also found by: reviewed, review, looked at.

    .LINK
    Get-LumennaOperation
    #>
    [CmdletBinding(SupportsShouldProcess = $true, ConfirmImpact = 'Low')]
    param(
        [Parameter(Mandatory = $true, Position = 0)]
        [string]
        $Project,

        [Parameter()]
        [string]
        $Profile
    )

    process {
        Invoke-LumennaAssist $PSCmdlet 'mark_reviewed' $PSBoundParameters
    }
}

function Set-LumennaProjectReview {
    <#
    .SYNOPSIS
    Set How Often a Project Is Reviewed

    .DESCRIPTION
    Sets how often a project comes up for review.

    .PARAMETER Project
    The project, by name.

    .PARAMETER Every
    How often, such as every week, every 2 weeks, every month, or never.

    .PARAMETER Profile
    The profile directory to use, instead of $env:LUMENNA_PROFILE or the platform's own.

    .NOTES
    Set-LumennaProjectReview is the assistant operation review_every (lum assist review_every), also found by: review, interval, how often.

    .LINK
    Get-LumennaOperation
    #>
    [CmdletBinding(SupportsShouldProcess = $true, ConfirmImpact = 'Low')]
    param(
        [Parameter(Mandatory = $true, Position = 0)]
        [string]
        $Project,

        [Parameter(Mandatory = $true, Position = 1)]
        [string]
        $Every,

        [Parameter()]
        [string]
        $Profile
    )

    process {
        Invoke-LumennaAssist $PSCmdlet 'review_every' $PSBoundParameters
    }
}

function Resolve-LumennaTask {
    <#
    .SYNOPSIS
    Answer the Planner's Question About a Task

    .DESCRIPTION
    Answers the planner's question about a task (its `asking` in Get-LumennaTaskDetail, put to the person first): keeps it, drops it, makes it repeat less often, or takes its date away.

    .PARAMETER Id
    The task's identifier: a whole UUID, or a prefix that names one task.

    .PARAMETER Answer
    One of the answers its question offers: `keep` (asked again later), `drop` (to the trash), `less-often` (a repeating task half as often), or `no-date` (its due date taken away).

    .PARAMETER Profile
    The profile directory to use, instead of $env:LUMENNA_PROFILE or the platform's own.

    .NOTES
    Resolve-LumennaTask is the assistant operation reconsider_task (lum assist reconsider_task), also found by: keep, drop, less often, stale, put off.

    .LINK
    Get-LumennaOperation
    #>
    [CmdletBinding(SupportsShouldProcess = $true, ConfirmImpact = 'Medium')]
    param(
        [Parameter(Mandatory = $true, Position = 0, ValueFromPipelineByPropertyName = $true)]
        [string]
        $Id,

        [Parameter(Mandatory = $true, Position = 1)]
        [string]
        $Answer,

        [Parameter()]
        [string]
        $Profile
    )

    process {
        Invoke-LumennaAssist $PSCmdlet 'reconsider_task' $PSBoundParameters
    }
}

function Undo-LumennaChange {
    <#
    .SYNOPSIS
    Undo

    .DESCRIPTION
    Undoes the last change made on this device, whoever made it: an app, a command, or an assistant.

    .PARAMETER Profile
    The profile directory to use, instead of $env:LUMENNA_PROFILE or the platform's own.

    .NOTES
    Undo-LumennaChange is the assistant operation undo (lum assist undo), also found by: undo, take back.

    .LINK
    Get-LumennaOperation
    #>
    [CmdletBinding(SupportsShouldProcess = $true, ConfirmImpact = 'Low')]
    param(
        [Parameter()]
        [string]
        $Profile
    )

    process {
        Invoke-LumennaAssist $PSCmdlet 'undo' $PSBoundParameters
    }
}

function Redo-LumennaChange {
    <#
    .SYNOPSIS
    Redo

    .DESCRIPTION
    Redoes what was last undone.

    .PARAMETER Profile
    The profile directory to use, instead of $env:LUMENNA_PROFILE or the platform's own.

    .NOTES
    Redo-LumennaChange is the assistant operation redo (lum assist redo), also found by: redo.

    .LINK
    Get-LumennaOperation
    #>
    [CmdletBinding(SupportsShouldProcess = $true, ConfirmImpact = 'Low')]
    param(
        [Parameter()]
        [string]
        $Profile
    )

    process {
        Invoke-LumennaAssist $PSCmdlet 'redo' $PSBoundParameters
    }
}
