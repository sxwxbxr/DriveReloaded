/* tslint:disable */
/* eslint-disable */

export class FileDecryptor {
    free(): void;
    [Symbol.dispose](): void;
    decryptChunk(chunk: Uint8Array | number[], last: boolean): Uint8Array;
    constructor(vault: VaultKey, header: Uint8Array | number[]);
}

/**
 * Grosse Dateien Stück für Stück: `header` zuerst hochladen, dann je Stück `encryptChunk`.
 */
export class FileEncryptor {
    free(): void;
    [Symbol.dispose](): void;
    encryptChunk(chunk: Uint8Array | number[], last: boolean): Uint8Array;
    constructor(vault: VaultKey);
    readonly header: Uint8Array;
}

export class RecoveryWrapping {
    private constructor();
    free(): void;
    [Symbol.dispose](): void;
    get data(): Uint8Array;
    set data(value: Uint8Array | number[]);
    words: string;
}

export class VaultKey {
    private constructor();
    free(): void;
    [Symbol.dispose](): void;
    /**
     * Neuer Tresorschlüssel beim Anlegen des Tresors.
     */
    static generate(): VaultKey;
}

/**
 * Was der Browser vor dem Entsperren über eine Hülle wissen muss.
 */
export class WrappingInfo {
    private constructor();
    free(): void;
    [Symbol.dispose](): void;
    get credentialId(): Uint8Array | undefined;
    set credentialId(value: Uint8Array | number[] | null | undefined);
    /**
     * `passphrase`, `passkey` oder `recovery` wie `kind` im Vertrag.
     */
    kind: string;
    get prfSalt(): Uint8Array | undefined;
    set prfSalt(value: Uint8Array | number[] | null | undefined);
}

/**
 * BLAKE3 des Klartexts als Hex, für `blake3` im Verzeichnis.
 */
export function blake3Hex(plain: Uint8Array | number[]): string;

/**
 * Grössen für Aufrufer, die Stücke selbst schneiden.
 */
export function chunkLen(): number;

export function decryptFile(vault: VaultKey, sealed: Uint8Array | number[]): Uint8Array;

export function describeWrapping(data: Uint8Array | number[]): WrappingInfo;

/**
 * Ganze Datei im Speicher, z. B. das Verzeichnis (höchstens 16 MB laut Vertrag).
 */
export function encryptFile(vault: VaultKey, plain: Uint8Array | number[]): Uint8Array;

/**
 * Wert für `header` eines Verzeichniseintrags aus dem Anfang des verschlüsselten Blobs.
 */
export function headerDigest(sealed: Uint8Array | number[]): string;

export function headerLen(): number;

export function newPrfSalt(): Uint8Array;

/**
 * Entschlüsselt das Verzeichnis (`GET …/directory`) und gibt es als JSON zurück, mit allen
 * unbekannten Feldern. Pfade sind dann schon geprüft (`Directory::validate`).
 */
export function openDirectory(vault: VaultKey, sealed: Uint8Array | number[]): string;

/**
 * Prüft und verschlüsselt das Verzeichnis für `PUT …/directory`.
 */
export function sealDirectory(vault: VaultKey, json: string): Uint8Array;

export function tagLen(): number;

export function unlockWithPassphrase(data: Uint8Array | number[], passphrase: string): VaultKey;

export function unlockWithPrf(data: Uint8Array | number[], prf_output: Uint8Array | number[]): VaultKey;

export function unlockWithRecovery(data: Uint8Array | number[], words: string): VaultKey;

export function wrapPasskey(vault: VaultKey, credential_id: Uint8Array | number[], prf_salt: Uint8Array | number[], prf_output: Uint8Array | number[]): Uint8Array;

export function wrapPassphrase(vault: VaultKey, passphrase: string): Uint8Array;

export function wrapRecovery(vault: VaultKey): RecoveryWrapping;

export type InitInput = RequestInfo | URL | Response | BufferSource | WebAssembly.Module;

export interface InitOutput {
    readonly memory: WebAssembly.Memory;
    readonly __wbg_filedecryptor_free: (a: number, b: number) => void;
    readonly __wbg_fileencryptor_free: (a: number, b: number) => void;
    readonly __wbg_get_recoverywrapping_data: (a: number) => [number, number];
    readonly __wbg_get_recoverywrapping_words: (a: number) => [number, number];
    readonly __wbg_get_wrappinginfo_credentialId: (a: number) => [number, number];
    readonly __wbg_get_wrappinginfo_kind: (a: number) => [number, number];
    readonly __wbg_get_wrappinginfo_prfSalt: (a: number) => [number, number];
    readonly __wbg_recoverywrapping_free: (a: number, b: number) => void;
    readonly __wbg_set_recoverywrapping_data: (a: number, b: number, c: number) => void;
    readonly __wbg_set_recoverywrapping_words: (a: number, b: number, c: number) => void;
    readonly __wbg_set_wrappinginfo_credentialId: (a: number, b: number, c: number) => void;
    readonly __wbg_set_wrappinginfo_kind: (a: number, b: number, c: number) => void;
    readonly __wbg_set_wrappinginfo_prfSalt: (a: number, b: number, c: number) => void;
    readonly __wbg_vaultkey_free: (a: number, b: number) => void;
    readonly __wbg_wrappinginfo_free: (a: number, b: number) => void;
    readonly blake3Hex: (a: number, b: number) => [number, number];
    readonly chunkLen: () => number;
    readonly decryptFile: (a: number, b: number, c: number) => [number, number, number, number];
    readonly describeWrapping: (a: number, b: number) => [number, number, number];
    readonly encryptFile: (a: number, b: number, c: number) => [number, number, number, number];
    readonly filedecryptor_decryptChunk: (a: number, b: number, c: number, d: number) => [number, number, number, number];
    readonly filedecryptor_new: (a: number, b: number, c: number) => [number, number, number];
    readonly fileencryptor_encryptChunk: (a: number, b: number, c: number, d: number) => [number, number, number, number];
    readonly fileencryptor_header: (a: number) => [number, number];
    readonly fileencryptor_new: (a: number) => [number, number, number];
    readonly headerDigest: (a: number, b: number) => [number, number, number, number];
    readonly headerLen: () => number;
    readonly newPrfSalt: () => [number, number, number, number];
    readonly openDirectory: (a: number, b: number, c: number) => [number, number, number, number];
    readonly sealDirectory: (a: number, b: number, c: number) => [number, number, number, number];
    readonly tagLen: () => number;
    readonly unlockWithPassphrase: (a: number, b: number, c: number, d: number) => [number, number, number];
    readonly unlockWithPrf: (a: number, b: number, c: number, d: number) => [number, number, number];
    readonly unlockWithRecovery: (a: number, b: number, c: number, d: number) => [number, number, number];
    readonly vaultkey_generate: () => [number, number, number];
    readonly wrapPasskey: (a: number, b: number, c: number, d: number, e: number, f: number, g: number) => [number, number, number, number];
    readonly wrapPassphrase: (a: number, b: number, c: number) => [number, number, number, number];
    readonly wrapRecovery: (a: number) => [number, number, number];
    readonly __wbindgen_exn_store: (a: number) => void;
    readonly __externref_table_alloc: () => number;
    readonly __wbindgen_externrefs: WebAssembly.Table;
    readonly __wbindgen_malloc: (a: number, b: number) => number;
    readonly __wbindgen_free: (a: number, b: number, c: number) => void;
    readonly __externref_table_dealloc: (a: number) => void;
    readonly __wbindgen_realloc: (a: number, b: number, c: number, d: number) => number;
    readonly __wbindgen_start: () => void;
}

export type SyncInitInput = BufferSource | WebAssembly.Module;

/**
 * Instantiates the given `module`, which can either be bytes or
 * a precompiled `WebAssembly.Module`.
 *
 * @param {{ module: SyncInitInput }} module - Passing `SyncInitInput` directly is deprecated.
 *
 * @returns {InitOutput}
 */
export function initSync(module: { module: SyncInitInput } | SyncInitInput): InitOutput;

/**
 * If `module_or_path` is {RequestInfo} or {URL}, makes a request and
 * for everything else, calls `WebAssembly.instantiate` directly.
 *
 * @param {{ module_or_path: InitInput | Promise<InitInput> }} module_or_path - Passing `InitInput` directly is deprecated.
 *
 * @returns {Promise<InitOutput>}
 */
export default function __wbg_init (module_or_path?: { module_or_path: InitInput | Promise<InitInput> } | InitInput | Promise<InitInput>): Promise<InitOutput>;
