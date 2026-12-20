import type { useTranslation, TranslationKey } from '../../i18n';
import type { KnowledgeGraphEdge } from '../../types/knowledge';
import { Building2, CalendarClock, CircleDot, FileText, Folder, GitFork, Landmark, MapPin, Tag, UserRound } from 'lucide-react';

type Translate = ReturnType<typeof useTranslation>['t'];
type NodeShape = 'circle' | 'diamond' | 'square' | 'hexagon';
type NodeKind = { label?: TranslationKey; icon: typeof FileText; shape: NodeShape; color: string };
const kinds = new Map<string, NodeKind>([
  ['source', {label:'knowledge.entityTypeLabel.source', icon: Folder, shape:'hexagon', color:'var(--color-accent)'}],
  ['document', {label:'knowledge.entityTypeLabel.document', icon: FileText, shape:'square', color:'var(--color-info)'}],
  ['tag', {label:'knowledge.entityTypeLabel.tag', icon: Tag, shape:'diamond', color:'var(--color-warning)'}],
  ['person', {label:'knowledge.entityTypeLabel.person', icon: UserRound, shape:'circle', color:'var(--color-danger)'}],
  ['place', {label:'knowledge.entityTypeLabel.place', icon: MapPin, shape:'circle', color:'var(--color-accent)'}],
  ['organization', {label:'knowledge.entityTypeLabel.organization', icon: Building2, shape:'circle', color:'var(--color-warning)'}],
  ['event', {label:'knowledge.entityTypeLabel.event', icon: CalendarClock, shape:'circle', color:'color-mix(in srgb, var(--color-danger) 55%, var(--color-warning))'}],
  ['concept', {label:'knowledge.entityTypeLabel.concept', icon: CircleDot, shape:'circle', color:'var(--color-info)'}],
  ['technology', {label:'knowledge.entityTypeLabel.technology', icon: GitFork, shape:'circle', color:'color-mix(in srgb, var(--color-info) 54%, var(--color-danger))'}],
  ['other', {label:'knowledge.entityTypeLabel.other', icon: Landmark, shape:'circle', color:'var(--color-text-secondary)'}],
]);
const relationLabels = new Map<string, TranslationKey>([
  ['co_occurs','knowledge.relationType.coOccurs'], ['links_to','knowledge.relationType.linksTo'],
  ['contains','knowledge.relationType.contains'], ['mentions','knowledge.relationType.mentions'],
  ['tagged','knowledge.relationType.tagged'],
  ['created_by','knowledge.relationType.creates'], ['depends_on','knowledge.relationType.depends'],
  ['part_of','knowledge.relationType.part'], ['related_to','knowledge.relationType.related'],
  ['uses','knowledge.relationType.uses'], ['contradicts','knowledge.relationType.contradicts'],
  ['extends','knowledge.relationType.extends'], ['implements','knowledge.relationType.implements'],
  ['customer_of','knowledge.relationType.customer'], ['protects','knowledge.relationType.protects'],
  ['student_of','knowledge.relationType.student'],
]);

export const isIndexKind = (kind: string) => ['source','document','tag'].includes(kind);
export const nodeKind = (kind: string) => kinds.get(kind) ?? kinds.get('other')!;
export function entityTypeLabel(kind: string, t: Translate) {
  const key = kinds.get(kind)?.label;
  return key ? t(key) : kind.replace(/_/g, ' ');
}
export function relationLabel(type: string, t: Translate) {
  const key = relationLabels.get(type);
  return key ? t(key) : type.replace(/_/g, ' ');
}
export function evidenceKind(edge: KnowledgeGraphEdge): TranslationKey {
  return edge.evidenceSource?.startsWith('legacy_') ? 'knowledge.legacyLink'
    : edge.evidenceSource === 'index' ? 'knowledge.indexRelation'
    : edge.evidenceSource === 'cooccurrence' ? 'knowledge.sharedEvidence' : 'knowledge.explicitEvidence';
}
