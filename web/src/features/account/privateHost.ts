/**
 * Nur im Tailnet oder Heimnetz erreichbar? Claude und ChatGPT verbinden sich aus ihrer Cloud und
 * kommen dann nicht an den Server.
 */
export function isPrivateHost(hostname: string): boolean {
  return (
    hostname === 'localhost' ||
    hostname.endsWith('.ts.net') ||
    hostname.endsWith('.local') ||
    /^(127\.|10\.|192\.168\.|172\.(1[6-9]|2\d|3[01])\.|100\.(6[4-9]|[7-9]\d|1[01]\d|12[0-7])\.)/.test(hostname)
  )
}
