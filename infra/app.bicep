// Schritt 2: der Dienst selbst. Setzt base.bicep, die Graph-Rechte und das Image in der Registry voraus.
targetScope = 'resourceGroup'

type bookingService = {
  @description('Kurzname für die Website: a–z, 0–9 und -')
  key: string
  @description('ID des Dienstes in Bookings')
  id: string
  @description('Websites, die buchen dürfen, z. B. https://www.example.com')
  origins: string[]
}

param name string = 'bookings'
param location string = resourceGroup().location
param identityName string = 'id-${name}'
param environmentName string = 'cae-${name}'
param registryName string = 'cr${uniqueString(resourceGroup().id, name)}'

@description('Version des Images in der Registry')
param imageTag string

@description('Buchungsseite, z. B. Termine@example.com')
param businessId string

@minLength(1)
param services bookingService[]

@description('Datenschutzerklärung der Website (Pflicht)')
param privacyUrl string

@description('Freiwillige Angaben: company, phone, note. Leer = nur Name und E-Mail')
param optionalFields string[] = []

param timeZone string = 'Europe/Zurich'

@minValue(0)
@maxValue(336)
param leadHours int = 24

@minValue(1)
@maxValue(90)
param horizonDays int = 21

@description('Obergrenze für Buchungen pro Stunde über alle Besucher')
param maxPerHour int = 30

param enabled bool = true

@description('Nur diese Netze dürfen zugreifen, z. B. die feste ausgehende IP des Webservers als 203.0.113.10/32. Leer = öffentlich')
param allowedIps string[] = []

resource identity 'Microsoft.ManagedIdentity/userAssignedIdentities@2023-01-31' existing = {
  name: identityName
}

resource registry 'Microsoft.ContainerRegistry/registries@2023-07-01' existing = {
  name: registryName
}

resource environment 'Microsoft.App/managedEnvironments@2024-03-01' existing = {
  name: environmentName
}

var originSettings = [
  for s in services: {
    name: 'BOOKING_ORIGINS_${toUpper(replace(s.key, '-', '_'))}'
    value: join(s.origins, ' ')
  }
]
var servicePairs = [for s in services: '${s.key}=${s.id}']

resource app 'Microsoft.App/containerApps@2024-03-01' = {
  name: 'ca-${name}'
  location: location
  identity: {
    type: 'UserAssigned'
    userAssignedIdentities: { '${identity.id}': {} }
  }
  properties: {
    environmentId: environment.id
    workloadProfileName: 'Consumption'
    configuration: {
      activeRevisionsMode: 'Single'
      registries: [{ server: registry.properties.loginServer, identity: identity.id }]
      ingress: {
        external: true
        targetPort: 8080
        transport: 'http'
        allowInsecure: false
        ipSecurityRestrictions: [
          for (range, i) in allowedIps: { name: 'erlaubt-${i}', ipAddressRange: range, action: 'Allow' }
        ]
      }
    }
    template: {
      containers: [
        {
          name: 'bookings'
          image: '${registry.properties.loginServer}/bookings-integration:${imageTag}'
          resources: { cpu: json('0.25'), memory: '0.5Gi' }
          env: concat(
            [
              { name: 'AZURE_CLIENT_ID', value: identity.properties.clientId }
              { name: 'BOOKING_BUSINESS_ID', value: businessId }
              { name: 'BOOKING_SERVICES', value: join(servicePairs, ' ') }
              { name: 'BOOKING_PRIVACY_URL', value: privacyUrl }
              { name: 'BOOKING_OPTIONAL_FIELDS', value: join(optionalFields, ' ') }
              { name: 'BOOKING_TIMEZONE', value: timeZone }
              { name: 'BOOKING_LEAD_HOURS', value: string(leadHours) }
              { name: 'BOOKING_HORIZON_DAYS', value: string(horizonDays) }
              { name: 'BOOKING_MAX_PER_HOUR', value: string(maxPerHour) }
              { name: 'BOOKING_ENABLED', value: enabled ? '1' : '0' }
              // Der Webserver reicht die Besucheradresse weiter, seine eigene wird übersprungen
              { name: 'TRUSTED_PROXIES', value: join(allowedIps, ' ') }
              { name: 'LOG_FORMAT', value: 'json' }
            ],
            originSettings
          )
          probes: [
            { type: 'Liveness', httpGet: { path: '/healthz', port: 8080 }, periodSeconds: 30 }
            { type: 'Readiness', httpGet: { path: '/healthz', port: 8080 }, periodSeconds: 30 }
          ]
        }
      ]
      // Genau eine Instanz: Bremse und Buchungssperre liegen im Arbeitsspeicher
      scale: { minReplicas: 1, maxReplicas: 1 }
    }
  }
}

output url string = 'https://${app.properties.configuration.ingress.fqdn}'
