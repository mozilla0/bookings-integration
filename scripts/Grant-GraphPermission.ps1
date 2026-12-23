#Requires -Version 7
#Requires -Modules Microsoft.Graph.Authentication
<#
.SYNOPSIS
    Erteilt der Managed Identity genau die zwei Graph-Rechte, die der Dienst braucht.
.DESCRIPTION
    Bookings.Read.All und BookingsAppointment.ReadWrite.All (Anwendungsrechte). Wiederholbar.
    Braucht «Privileged Role Administrator» oder «Global Administrator».
    Achtung: Die Rechte gelten für alle Buchungsseiten im Tenant.
.PARAMETER PrincipalId
    Objekt-ID der Managed Identity (Ausgabe identityPrincipalId von base.bicep).
.EXAMPLE
    ./Grant-GraphPermission.ps1 -PrincipalId 1a2b… -WhatIf
#>
[CmdletBinding(SupportsShouldProcess)]
param(
    [Parameter(Mandatory)][guid]$PrincipalId,
    [string]$TenantId
)
$ErrorActionPreference = 'Stop'
$roles = 'Bookings.Read.All', 'BookingsAppointment.ReadWrite.All'
$v1 = 'https://graph.microsoft.com/v1.0'

$connect = @{ Scopes = 'AppRoleAssignment.ReadWrite.All', 'Application.Read.All'; NoWelcome = $true }
if ($TenantId) { $connect.TenantId = $TenantId }
Connect-MgGraph @connect

$graph = Invoke-MgGraphRequest -Uri "$v1/servicePrincipals(appId='00000003-0000-0000-c000-000000000000')?`$select=id,appRoles"
$have = (Invoke-MgGraphRequest -Uri "$v1/servicePrincipals/$PrincipalId/appRoleAssignments").value
foreach ($name in $roles) {
    $role = $graph.appRoles | Where-Object { $_.value -eq $name -and $_.allowedMemberTypes -contains 'Application' }
    if (-not $role) { throw "Recht $name in Microsoft Graph nicht gefunden." }
    if ($have | Where-Object { $_.appRoleId -eq $role.id }) { Write-Host "$name ist schon erteilt"; continue }
    if ($PSCmdlet.ShouldProcess("$PrincipalId", "Recht $name erteilen")) {
        $body = @{ principalId = "$PrincipalId"; resourceId = $graph.id; appRoleId = $role.id } | ConvertTo-Json
        $null = Invoke-MgGraphRequest -Method POST -Uri "$v1/servicePrincipals/$PrincipalId/appRoleAssignments" -Body $body -ContentType 'application/json'
        Write-Host "$name erteilt"
    }
}
