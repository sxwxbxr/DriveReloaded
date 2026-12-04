/**
 * Datenmodell der Weboberfläche. Abgeleitet aus dem API-Vertrag `docs/api/openapi.yaml`
 * (generiert in `schema.gen.ts`), aber in camelCase und mit Pflichtfeldern, die der Vertrag
 * als „planned“ zusagt. Die Übersetzung von der Leitung ins Modell macht nur die HTTP-Schicht.
 * Zeiten sind Unix-Sekunden (UTC), Grössen Bytes.
 */
import type { components } from './schema.gen'

export type EntryId = string

export interface DriveEntry {
  /** Stabil über Umbenennen und Verschieben. */
  id: EntryId
  name: string
  /** Relativ zur Ablage, `/` als Trenner, ohne führenden `/`. */
  path: string
  isDir: boolean
  size: number
  /** `0`, wenn unbekannt (Bibliothek, Tresor). */
  modified: number
  /** Ändert sich bei jeder Änderung; wird als `if_match` mitgeschickt. */
  rev?: string
  mime?: string
  vault?: boolean
  /** Nur in der Fotoansicht: Aufnahmetag `YYYY-MM-DD` (EXIF, sonst Änderungstag). */
  takenOn?: string
  /** Nur in Suchergebnissen: Ausschnitt um die Fundstelle im Inhalt, Treffer in « ». */
  snippet?: string
}

export interface TrashedEntry {
  /** Eigene Nummer des Papierkorbs, nicht die id des früheren Eintrags. */
  id: EntryId
  name: string
  /** Ort vor dem Löschen. */
  path: string
  isDir: boolean
  deletedAt: number
}

export type TokenKind = components['schemas']['Token']['kind']
export type TokenScope = components['schemas']['Scope']

/** API-Token für einen KI-Client (MCP) oder ein Gerät (Sync). Das Geheimnis gibt es nur beim Anlegen. */
export interface ApiToken {
  id: string
  name: string
  kind: TokenKind
  scope: TokenScope
  createdAt: number
  lastUsedAt: number | null
  /** Nur bei Tokens aus OAuth (1 h); `null` = unbegrenzt */
  expiresAt: number | null
}

export type NewToken = Pick<ApiToken, 'name' | 'kind' | 'scope'>

/** Eigene ausgehende Freigabe (GET /shares). */
export interface OutgoingShare {
  id: string
  /** Aktueller Pfad beim Besitzer */
  path: string
  userName: string
  permission: TokenScope
  createdAt: number
}

/** Eine eigene Änderung über die API; Samba und Änderungen direkt auf dem Pi fehlen. */
export interface Activity {
  id: number
  at: number
  /** Nutzername des Handelnden. */
  user: string
  /** Web-Sitzung, KI-Zugang (MCP) oder Gerät (Sync). */
  via: 'session' | 'mcp' | 'device'
  action: 'upload' | 'create_folder' | 'move' | 'delete' | 'restore' | 'restore_version' | 'share' | 'unshare'
  /** Bei `move` die Quelle. */
  path: string
  /** `move`: neuer Pfad; `share`/`unshare`: Empfänger. */
  to: string | null
}

/** Einträge je Seite von GET /activity. */
export const ACTIVITY_PAGE_SIZE = 50


/** Frühere Fassung einer Datei. */
export interface FileVersion {
  id: number
  size: number
  createdAt: number
  label: string | null
}

export interface Account {
  /** Anmeldename, unveränderlich. */
  name: string
  /** Frei gewählt; angezeigt statt `name`, wenn gesetzt. */
  displayName: string | null
  isAdmin: boolean
  usedBytes: number
  /** `null`: kein Kontingent gesetzt. */
  quotaBytes: number | null
  /** Grösste Datei, die der Server annimmt. */
  maxUploadBytes: number
}

export interface Passkey {
  id: string
  name: string
  createdAt: number
}

export interface UploadProgress {
  loadedBytes: number
  totalBytes: number
}

/** Plattformen, für die es den Sync-Client gibt (GET /client/latest). */
export type ClientPlatform = 'windows-x86_64' | 'macos-aarch64' | 'macos-x86_64'

export interface ClientRelease {
  version: string
  size: number
  /** Relativ, gleiche Anmeldung; taugt direkt als Download-Link. */
  url: string
}

export type ApiErrorCode = components['schemas']['ErrorCode']

export class ApiError extends Error {
  readonly code: ApiErrorCode

  constructor(code: ApiErrorCode, message: string) {
    super(message)
    this.name = 'ApiError'
    this.code = code
  }
}

/** Der Server war nicht erreichbar (kein Netz, Pi aus); es kam keine Antwort. */
export class NetworkError extends Error {
  constructor() {
    super('Keine Verbindung')
    this.name = 'NetworkError'
  }
}

export function isApiError(error: unknown, code: ApiErrorCode): boolean {
  return error instanceof ApiError && error.code === code
}
