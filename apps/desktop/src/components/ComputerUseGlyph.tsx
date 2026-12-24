/** The same trail marks the entry point and the native Stop surface. */
export function ComputerUseGlyph({ size = 18, fast = false }: { size?: number; fast?: boolean }) {
  return <svg aria-hidden="true" width={size} height={size} viewBox="0 0 24 24" fill="none"
    stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round">
    <circle cx="4" cy="18" r="1.7" />
    <path d="M5.7 18h3a3.5 3.5 0 0 0 0-7H7A3.5 3.5 0 0 1 7 4h5.5" strokeDasharray={fast ? '2.5 3' : undefined} />
    <path d="m12.5 8.5 9.1 4.1-4 1.5-1.4 4.1z" fill="currentColor" strokeWidth="1.3" />
    {fast && <path d="m17 4 1.6-1.6M19.5 7H22" strokeWidth="1.6" />}
  </svg>;
}
