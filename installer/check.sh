#!/usr/bin/env bash
# Prüft Schritt für Schritt, ob DriveReloaded unter einer öffentlichen Adresse erreichbar ist
# (z. B. über einen Cloudflare-Tunnel), und sagt bei jedem roten Punkt, was zu tun ist.
#   sudo drivereloaded-check https://drive.example.org
# Ohne Adresse wird die eingestellte (DR_ORIGIN) geprüft.
# Deutsche Anführungszeichen in Hinweisen sind gewollt
# shellcheck disable=SC1111
set -uo pipefail

ENV=/etc/drivereloaded.env
fehler=0
gut() { printf '  \033[32m✓\033[0m %s\n' "$1"; }
schlecht() {
  printf '  \033[31m✗\033[0m %s\n    → %s\n' "$1" "$2"
  fehler=$((fehler + 1))
}

origin_eingestellt() { sed -n 's/^DR_ORIGIN=//p' "$ENV" 2>/dev/null | tail -1; }

pruefe_lokal() {
  if curl -fsS -m 5 http://127.0.0.1:8080/api/health >/dev/null 2>&1; then
    gut "Dienst läuft auf diesem Rechner"
  else
    schlecht "Dienst antwortet lokal nicht" "sudo systemctl status drivereloaded; Log: journalctl -u drivereloaded"
  fi
}

pruefe_dns() {
  local host=$1
  if getent hosts "$host" >/dev/null; then
    gut "Name $host ist auflösbar"
  else
    schlecht "Name $host ist nicht auflösbar" "Bei Cloudflare unter DNS einen Eintrag für $host anlegen (beim Tunnel: Public Hostname)"
  fi
}

pruefe_tunnel() {
  if ! command -v cloudflared >/dev/null; then
    schlecht "cloudflared ist nicht installiert" "Anleitung „Zugang von aussen“, Schritt 1"
  elif systemctl is-active -q cloudflared; then
    gut "Cloudflare-Tunnel läuft"
  else
    schlecht "Cloudflare-Tunnel läuft nicht" "sudo systemctl enable --now cloudflared; Log: journalctl -u cloudflared"
  fi
}

# Über das Internet mit einem öffentlich gültigen Zertifikat, Antwort vom eigenen Dienst
pruefe_https() {
  local url=$1 antwort
  if ! antwort=$(curl -fsS -m 15 "$url/api/health" 2>&1); then
    case "$antwort" in
      *certificate* | *SSL*) schlecht "Zertifikat für $url ist nicht gültig" "Beim Tunnel stellt Cloudflare das Zertifikat; prüfe, ob der Eintrag bei Cloudflare auf „Proxied“ (orange Wolke) steht" ;;
      *) schlecht "$url/api/health ist nicht erreichbar ($antwort)" "Im Tunnel muss der Public Hostname auf http://localhost:8080 zeigen" ;;
    esac
  elif [[ "$antwort" == *'"status":"ok"'* ]]; then
    gut "$url antwortet über HTTPS"
  elif [[ "$antwort" == *'"status":"maintenance"'* ]]; then
    schlecht "$url ist erreichbar, aber im Wartungsmodus" "Wartungsmodus in der Verwaltung beenden"
  else
    schlecht "$url antwortet, aber nicht DriveReloaded" "Im Tunnel muss der Public Hostname auf http://localhost:8080 zeigen"
  fi
}

# Passkeys gelten nur für die Adresse, unter der sie angelegt wurden
pruefe_origin() {
  local url=$1 jetzt
  jetzt=$(origin_eingestellt)
  if [ "$jetzt" = "$url" ]; then
    gut "Server ist auf $url eingestellt"
  else
    schlecht "Server ist auf ${jetzt:-nichts} eingestellt, nicht auf $url" \
      "In $ENV DR_ORIGIN=$url setzen, sudo systemctl restart drivereloaded, dann je Konto einen neuen Passkey (Anleitung „Adresse wechseln“)"
  fi
}

main() {
  local url=${1:-$(origin_eingestellt)} host
  url=${url%/}
  [[ "$url" =~ ^https://[A-Za-z0-9.-]+$ ]] || { echo "Aufruf: drivereloaded-check https://<deine-domain>" >&2; exit 2; }
  host=${url#https://}
  echo "Prüfe $url"
  pruefe_lokal
  case "$host" in
    *.local)
      if systemctl is-active -q avahi-daemon; then gut "$host wird im Heimnetz bekannt gemacht (avahi)"; else
        schlecht "avahi-daemon läuft nicht, $host ist im Heimnetz nicht auffindbar" "sudo systemctl enable --now avahi-daemon"
      fi
      echo "  · $host ist nur im Heimnetz erreichbar, für den Zugang von aussen eine eigene Domain prüfen" ;;
    *) pruefe_dns "$host"; pruefe_tunnel; pruefe_https "$url"; pruefe_origin "$url" ;;
  esac
  if [ "$fehler" = 0 ]; then echo "Alles bereit."; else echo "$fehler Punkt(e) offen."; fi
  [ "$fehler" = 0 ]
}

if [ "${BASH_SOURCE[0]}" = "$0" ]; then main "$@"; fi
