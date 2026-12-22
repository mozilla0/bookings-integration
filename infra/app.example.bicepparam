// Kopieren nach app.bicepparam (wird von Git ignoriert) und ausfüllen
using 'app.bicep'

param imageTag = '1.0.0'
param businessId = 'Termine@example.com'
param privacyUrl = 'https://www.example.com/datenschutz'
param services = [
  {
    key: 'beratung'
    id: '00000000-0000-0000-0000-000000000000'
    origins: ['https://www.example.com']
  }
]
