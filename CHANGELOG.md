# Änderungen

Format nach [Keep a Changelog](https://keepachangelog.com/de/1.1.0/), Versionen nach [SemVer](https://semver.org/lang/de/).

## [Unveröffentlicht]

### Neu
- Kalender zum Einbauen in die Website (`examples/kalender.html`)
- `allowedIps`: Zugriff auf den eigenen Webserver beschränken
- Anleitung für ein reines Cloud-Postfach in einer Hybrid-Umgebung

### Geändert
- Hinweise zu CAPTCHA, Datenschutz und Aufbewahrung präzisiert

## [1.0.0] – 2026-12-22

### Neu
- Freie Termine aus Microsoft Bookings abfragen und buchen, mehrere Dienste und Websites
- Anmeldung nur mit Managed Identity, Betrieb auf Azure Container Apps (Bicep)
- Buchungssperre gegen Doppelbuchungen, auch bei gleichzeitigen Anfragen
- Scripts für Graph-Rechte, IDs aus Bookings und das Löschen alter Termine
- Beispielformular für die Website

### Sicherheit
- Keine Personendaten im Protokoll, Zähler nur als Prüfsumme, freiwillige Felder standardmässig aus
- Pflicht zur Datenschutzerklärung, Bremsen pro IP-Adresse, E-Mail-Adresse und insgesamt
