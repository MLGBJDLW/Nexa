import { invoke } from '@tauri-apps/api/core';
import type { EvidenceRef } from '../types/evidence';

export type EvidenceAssessment = 'unreviewed' | 'supports' | 'uncertain' | 'conflicts';
export interface CollectionSummary { id: string; title: string }
export interface CollectedEvidence { reference: EvidenceRef; title: string; path: string; content: string; assessment: EvidenceAssessment }
export interface EvidenceCollection { summary: CollectionSummary; items: CollectedEvidence[] }

export const listCollections = () => invoke<CollectionSummary[]>('list_evidence_collections');
export const getCollection = (id: string) => invoke<EvidenceCollection>('get_evidence_collection', { id });
export const createCollection = (title: string) => invoke<CollectionSummary>('create_evidence_collection', { title });
export const collectEvidence = (id: string, reference: EvidenceRef) => invoke<void>('save_collection_evidence', { id, reference });
export const reviewEvidence = (id: string, reference: EvidenceRef, assessment: EvidenceAssessment | null) =>
  invoke<void>('review_collection_evidence', { id, reference, assessment });
export const deleteCollection = (id: string) => invoke<void>('delete_evidence_collection', {id});
const selectedKey = 'nexa.evidence.collection';
export function activeCollection() { return localStorage.getItem(selectedKey) ?? ''; }
export function selectCollection(id: string) { localStorage.setItem(selectedKey, id); }
