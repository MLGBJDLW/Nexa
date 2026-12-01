import type { EvidenceRef } from '../../types/evidence';

export interface ClaimPassage {
  reference: EvidenceRef;
  quote: string;
  title: string;
  origin: number | null;
  reason: string | null;
  comparison: EvidenceRef | null;
  comparisonMissing: boolean;
}
export interface CollectionClaim {
  id: string;
  sentence: string;
  revision: number;
  passages: ClaimPassage[];
}
export interface CollectionReview {
  claims: CollectionClaim[];
  reports: { id: string; path: string }[];
}
export interface SourceChange {
  old: EvidenceRef;
  oldQuote: string;
  current: EvidenceRef | null;
  candidateText: string | null;
  status: 'unavailable' | 'ambiguous' | 'compare' | 'context' | 'unchanged';
}
export interface ReportInspection {
  documentHash: string;
  identityMatches: boolean;
  unavailable: number;
  claims: {
    sentence: string;
    actual: string | null;
    paragraph: number | null;
    anchorStatus: 'intact' | 'edited' | 'unlocated';
    sources: SourceChange[];
  }[];
}

// A shared published identifier is a lead for the reviewer. It may indicate
// background material, so it never establishes an origin by itself.
export function sharedIdentifiers(quote: string, others: string[]): string[] {
  const ids = (s: string) => {
    const published = s.match(/\b(?:10\.\d{4,9}\/[A-Z0-9./:()_-]+|NCT\d{8}|ISRCTN\d{8})\b/gi) ?? [];
    const reports = Array.from(
      s.matchAll(
        /(?:\breport\s+(?:no\.?|id)|报告编号|報告編號)\s*[:：#]?\s*([A-Z][A-Z0-9]*(?:[-/._:][A-Z0-9]+)+)(?![A-Z0-9]|[-/._:#@][A-Z0-9])/gi,
      ),
      (m) => m[1],
    ).filter((id) => /\d/.test(id));
    return new Set([...published, ...reports].map((x) => x.toUpperCase()));
  };
  const related = new Set(others.flatMap((s) => [...ids(s)]));
  return [...ids(quote)].filter((id) => related.has(id));
}
