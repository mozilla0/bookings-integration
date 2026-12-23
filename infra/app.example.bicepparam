// Kopieren nach app.bicepparam (wird von Git ignoriert) und ausfüllen
using 'app.bicep'

param imageTag = '1.0.0'
param businessId = 'Termine@example.com'
param privacyUrl = 'https://www.example.com/datenschutz'
// Nur der eigene Webserver darf zugreifen (siehe README, «Zugriff einschränken»)
// param allowedIps = ['203.0.113.10/32']
param services = [
  {
    key: 'beratung'
    id: '00000000-0000-0000-0000-000000000000'
    origins: ['https://www.example.com']
  }
]
