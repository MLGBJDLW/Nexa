import { placeLabels, VIEWBOX_WIDTH, VIEWBOX_HEIGHT, buildDegreeMap, sortNodesByImportance, computeLayout, type GraphMode, type PositionedNode } from './graphLayout';
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type PointerEvent as ReactPointerEvent, type ReactNode } from 'react';
import { createPortal } from 'react-dom';
import { GraphViewport } from './GraphViewport';
import { useGraphPage } from './useGraphPage';
import { GraphFilters } from './GraphFilters';
import { nodeKind, entityTypeLabel, relationLabel, isIndexKind, evidenceKind } from './graphCatalog';
import { OverlayProvider } from '../ui/overlay/OverlayProvider';
import { NexaSelect } from '../ui/overlay';
import { useNavigate } from 'react-router';
import {
  BookOpen, CircleDot, ArrowLeftRight, GitFork, Loader2, MessageSquare, Network, PlusCircle, Search,
  ArrowLeft, ChevronLeft, ChevronRight, Rows3, Waypoints,
} from 'lucide-react';
import { toast } from 'sonner';
import * as api from '../../lib/api';
import type { Source } from '../../types';
import type {
  KnowledgeGraph,
  KnowledgeGraphEdge,
  KnowledgeGraphNode,
} from '../../types/knowledge';
import { useTranslation, type TranslationKey } from '../../i18n';
import { FileBadge } from '../ui/FileBadge';
import { CollectPassage } from '../../features/knowledge/CollectPassage';
import { KnowledgeRelationList } from './KnowledgeRelationList';
import { Button } from '../ui/Button';
import { EmptyState } from '../ui/EmptyState';
import { formatUserError } from '../../lib/userError';
import {
  GRAPH_AGENT_USAGE_EVENT,
  buildGraphAgentContext,
  buildGraphCollectionContext,
  readGraphAgentUsage,
  saveGraphAgentContext,
  type GraphAgentContext,
} from '../../lib/knowledgeGraphAgent';
import {
  buildRelationBundles,
  isUndirectedRelationType,
  relationArrow,
  relationCategory,
  type KnowledgeGraphRelationBundle,
  type RelationCategory,
  type RelationDirection,
} from '../../lib/knowledgeGraphRelations';

type Translate = ReturnType<typeof useTranslation>['t'];

type SuggestedGraphArtifact = {
  id: string;
  kind: 'graph_relation_candidate' | 'entity_merge_candidate';
  title: string;
  sourceEntityId: string;
  targetEntityId: string;
  relationType: string;
  confidence: number;
};

const RELATION_CATEGORY_LABEL_KEYS: Record<RelationCategory, TranslationKey> = {
  conflict: 'knowledge.relationCategory.conflict',
  causal: 'knowledge.relationCategory.causal',
  hierarchy: 'knowledge.relationCategory.hierarchy',
  event: 'knowledge.relationCategory.event',
  social: 'knowledge.relationCategory.social',
  general: 'knowledge.relationCategory.general',
};
const RELATION_DIRECTION_LABEL_KEYS: Record<RelationDirection, TranslationKey> = {
  directed: 'knowledge.relationDirection.directed',
  bidirectional: 'knowledge.relationDirection.bidirectional',
  undirected: 'knowledge.relationDirection.undirected',
};
const GRAPH_MODE_LABEL_KEYS: Record<GraphMode, TranslationKey> = {
  focus: 'knowledge.graphMode.focus',
  overview: 'knowledge.graphMode.overview',
  atlas: 'knowledge.graphMode.atlas',
};
const NODE_BUDGET_OPTIONS = [40, 100, 160, 250];
const DEFAULT_GRAPH_VIEWBOX = { x: 0, y: 0, width: VIEWBOX_WIDTH, height: VIEWBOX_HEIGHT };
const DRAG_MOVE_THRESHOLD = 3;

const RELATION_CATEGORY_STYLE: Record<RelationCategory, {
  id: RelationCategory;
  text: string;
  color: string;
  badge: 'default' | 'success' | 'warning' | 'danger' | 'info';
  dash?: string;
}> = {
  conflict: { id: 'conflict', text: 'text-danger', color: 'var(--color-danger)', badge: 'danger', dash: '8 5' },
  causal: { id: 'causal', text: 'text-warning', color: 'var(--color-warning)', badge: 'warning' },
  hierarchy: { id: 'hierarchy', text: 'text-info', color: 'var(--color-accent)', badge: 'info', dash: '4 3' },
  event: { id: 'event', text: 'text-danger', color: 'var(--color-danger)', badge: 'danger', dash: '2 4' },
  social: { id: 'social', text: 'text-info', color: 'var(--color-info)', badge: 'info' },
  general: { id: 'general', text: 'text-text-secondary', color: 'var(--color-text-tertiary)', badge: 'default' },
};

function graphModeLabel(mode: GraphMode, t: Translate) {
  return t(GRAPH_MODE_LABEL_KEYS[mode]);
}

function relationCategoryLabel(category: RelationCategory, t: Translate) {
  return t(RELATION_CATEGORY_LABEL_KEYS[category]);
}

function relationDirectionLabel(direction: RelationDirection, t: Translate) {
  return t(RELATION_DIRECTION_LABEL_KEYS[direction]);
}

function shortPath(path: string) {
  const normalized = path.replace(/\\/g, '/');
  const parts = normalized.split('/').filter(Boolean);
  return parts.slice(-2).join('/') || path;
}

function formatCompactChars(value: number) {
  if (!Number.isFinite(value) || value <= 0) return '0';
  if (value < 1000) return String(Math.round(value));
  const kilo = value / 1000;
  return `${kilo.toFixed(kilo < 10 ? 1 : 0)}k`;
}

function buildSuggestedGraphArtifacts(artifacts: api.DreamArtifact[]): SuggestedGraphArtifact[] {
  const suggestions: SuggestedGraphArtifact[] = [];
  for (const artifact of artifacts) {
    if (artifact.kind !== 'graph_relation_candidate' && artifact.kind !== 'entity_merge_candidate') {
      continue;
    }
    const payload = artifact.payloadJson;
    if (!payload || typeof payload !== 'object') {
      continue;
    }
    const record = payload as Record<string, unknown>;
    const sourceEntityId = stringValue(record.sourceEntityId) ?? stringValue(record.canonicalEntityId);
    const targetEntityId = stringValue(record.targetEntityId) ?? stringValue(record.duplicateEntityId);
    if (!sourceEntityId || !targetEntityId || sourceEntityId === targetEntityId) {
      continue;
    }
    suggestions.push({
      id: artifact.id,
      kind: artifact.kind,
      title: artifact.title,
      sourceEntityId,
      targetEntityId,
      relationType: stringValue(record.relationType) ?? (artifact.kind === 'entity_merge_candidate' ? 'same_as' : 'related_to'),
      confidence: artifact.confidence,
    });
  }
  return suggestions;
}

function stringValue(value: unknown): string | null {
  return typeof value === 'string' && value.trim().length > 0 ? value.trim() : null;
}

function pickDefaultNodeId(nodes: KnowledgeGraphNode[], edges: KnowledgeGraphEdge[]) {
  return sortNodesByImportance(nodes, buildDegreeMap(edges))[0]?.id ?? null;
}

function nodeMatchesSearch(node: KnowledgeGraphNode, query: string) {
  if (!query) return true;
  return (
    node.label.toLowerCase().includes(query) ||
    node.description.toLowerCase().includes(query) ||
    Boolean(node.aliases?.some((alias) => alias.toLowerCase().includes(query)))
  );
}

function collectNeighborIds(edges: KnowledgeGraphEdge[], ids: Set<string>) {
  const neighbors = new Set<string>();
  for (const edge of edges) {
    if (ids.has(edge.source)) neighbors.add(edge.target);
    if (ids.has(edge.target)) neighbors.add(edge.source);
  }
  return neighbors;
}

function buildVisibleGraph(
  graph: KnowledgeGraph | null,
  searchText: string,
  graphMode: GraphMode,
  anchorNodeId: string | null,
  selectedBundleId: string | null,
  maxVisibleNodes: number,
) {
  const nodes = graph?.nodes ?? [];
  // Native pages already include the scoped neighbors of each exact match.
  if (graph?.matchedNodeIds) return {nodes, edges:graph.edges, hiddenNodeCount:0};
  const edges = graph?.edges ?? [];
  const query = searchText.trim().toLowerCase();
  const degree = buildDegreeMap(edges);
  const rankedNodes = sortNodesByImportance(nodes, degree);
  const nodeById = new Map(nodes.map((node) => [node.id, node]));
  const requiredIds = new Set<string>();
  const selectedBundleNodeIds = selectedBundleId?.split('::').filter(Boolean) ?? [];
  for (const id of selectedBundleNodeIds) {
    if (nodeById.has(id)) requiredIds.add(id);
  }
  if (anchorNodeId && nodeById.has(anchorNodeId)) requiredIds.add(anchorNodeId);

  let orderedIds: string[] = [];
  if (query) {
    requiredIds.clear();
    const matchedIds = new Set(nodes.filter((node) => nodeMatchesSearch(node, query)).map((node) => node.id));
    const neighborIds = collectNeighborIds(edges, matchedIds);
    orderedIds = [
      ...rankedNodes.filter((node) => matchedIds.has(node.id)).map((node) => node.id),
      ...rankedNodes.filter((node) => neighborIds.has(node.id)).map((node) => node.id),
    ];
  } else if (graphMode === 'focus' && requiredIds.size > 0) {
    const firstHop = collectNeighborIds(edges, requiredIds);
    const secondHop = collectNeighborIds(edges, firstHop);
    orderedIds = [
      ...rankedNodes.filter((node) => requiredIds.has(node.id)).map((node) => node.id),
      ...rankedNodes.filter((node) => firstHop.has(node.id)).map((node) => node.id),
      ...rankedNodes.filter((node) => secondHop.has(node.id) && !requiredIds.has(node.id)).map((node) => node.id),
    ];
  } else {
    orderedIds = rankedNodes.map((node) => node.id);
  }
  const candidateIds = [...new Set([...requiredIds, ...orderedIds.filter(id => nodeById.has(id))])];
  const limitedIds = candidateIds.slice(0, maxVisibleNodes);
  const visibleNodeIds = new Set(limitedIds);
  const visibleNodes = limitedIds.map((id) => nodeById.get(id)).filter((node): node is KnowledgeGraphNode => Boolean(node));
  const visibleEdges = edges.filter((edge) => visibleNodeIds.has(edge.source) && visibleNodeIds.has(edge.target));

  return {
    nodes: visibleNodes,
    edges: visibleEdges,
    hiddenNodeCount: Math.max(0, candidateIds.length - visibleNodes.length),
  };
}

function manualNodePositionKey(graphMode: GraphMode, nodeId: string) {
  return `${graphMode}:${nodeId}`;
}

function relationOffset(index: number, total: number) {
  if (total <= 1) return 0;
  return (index - (total - 1) / 2) * 18;
}

function edgePath(source: PositionedNode, target: PositionedNode, offset = 0) {
  const dx = target.x - source.x;
  const dy = target.y - source.y;
  const length = Math.hypot(dx, dy) || 1;
  const nx = -dy / length;
  const ny = dx / length;
  const curve = Math.min(80, Math.max(-80, dx * 0.08));
  const cx = (source.x + target.x) / 2 - dy * 0.08 + nx * offset;
  const cy = (source.y + target.y) / 2 + curve + ny * offset;
  // Leave room for arrowheads outside the node fill.
  const startLength = Math.hypot(cx - source.x, cy - source.y) || 1;
  const endLength = Math.hypot(cx - target.x, cy - target.y) || 1;
  const sx = source.x + (cx - source.x) * (source.radius + 2) / startLength;
  const sy = source.y + (cy - source.y) * (source.radius + 2) / startLength;
  const tx = target.x + (cx - target.x) * (target.radius + 3) / endLength;
  const ty = target.y + (cy - target.y) * (target.radius + 3) / endLength;
  return `M ${sx} ${sy} Q ${cx} ${cy} ${tx} ${ty}`;
}

function bundleMidpoint(source: PositionedNode, target: PositionedNode) {
  return {
    x: (source.x + target.x) / 2,
    y: (source.y + target.y) / 2,
  };
}

function computeGraphViewBox(nodes: PositionedNode[], graphMode: GraphMode) {
  if (nodes.length === 0 || graphMode === 'atlas') return DEFAULT_GRAPH_VIEWBOX;

  let minX = Infinity;
  let maxX = -Infinity;
  let minY = Infinity;
  let maxY = -Infinity;
  for (const node of nodes) {
    const labelPadding = graphMode === 'focus' ? 52 : 38;
    minX = Math.min(minX, node.x - node.radius - labelPadding);
    maxX = Math.max(maxX, node.x + node.radius + labelPadding);
    minY = Math.min(minY, node.y - node.radius - labelPadding);
    maxY = Math.max(maxY, node.y + node.radius + labelPadding);
  }

  const minWidth = graphMode === 'focus' ? 480 : 720;
  const minHeight = graphMode === 'focus' ? 360 : 460;
  const naturalWidth = Math.max(1, maxX - minX);
  const naturalHeight = Math.max(1, maxY - minY);
  const width = Math.min(VIEWBOX_WIDTH, Math.max(minWidth, naturalWidth));
  const height = Math.min(VIEWBOX_HEIGHT, Math.max(minHeight, naturalHeight));
  const centerX = (minX + maxX) / 2;
  const centerY = (minY + maxY) / 2;
  const x = Math.max(0, Math.min(VIEWBOX_WIDTH - width, centerX - width / 2));
  const y = Math.max(0, Math.min(VIEWBOX_HEIGHT - height, centerY - height / 2));

  return {
    x: Math.round(x),
    y: Math.round(y),
    width: Math.round(width),
    height: Math.round(height),
  };
}

function Fullscreen({children, close}: {children:ReactNode; close:() => void}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const { t } = useTranslation();
  useLayoutEffect(() => {
    const node = dialog.current!;
    node.showModal();
    return () => node.close();
  }, []);
  return createPortal(<dialog className="kg-fullscreen" ref={dialog} aria-label={t('knowledge.relationshipGraph')}
    onClickCapture={event => { if ((event.target as Element).closest('.file-badge-shell')) requestAnimationFrame(close); }}
    onCancel={event => { event.preventDefault(); close(); }}>
    <OverlayProvider local>{children}</OverlayProvider>
  </dialog>, document.body);
}

export function KnowledgeGraphView({ onOpenInsights, revision }: { onOpenInsights?: () => void; revision?: string } = {}) {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const graphSvgRef = useRef<SVGSVGElement | null>(null);
  const dragStateRef = useRef<{
    nodeId: string;
    pointerId: number;
    startClientX: number;
    startClientY: number;
    moved: boolean;
  } | null>(null);
  const suppressClickNodeRef = useRef<string | null>(null);
  const page = useGraphPage(revision);
  const { options, graph, error: graphError, loading, reload: loadGraph } = page;
  const { sourceId:selectedSourceId, pathPrefix, type:entityFilter, relation:relationFilter, query:searchText,
    mode:graphMode, limit:maxVisibleNodes, focusId, offset } = options;
  const [sources, setSources] = useState<Source[]>([]);
  const [fullscreen, setFullscreen] = useState(false);
  const [inspector, setInspector] = useState(true);
  const [selectedNodeId, setSelectedNodeId] = useState<string | null>(null);
  const [selectedBundleId, setSelectedBundleId] = useState<string | null>(null);
  const [showExpandedRelations, setShowExpandedRelations] = useState(false);
  const [readingView, setReadingView] = useState(false);
  const [manualNodePositions, setManualNodePositions] = useState<Record<string, { x: number; y: number }>>({});
  const [draggingNodeId, setDraggingNodeId] = useState<string | null>(null);
  const [hoveredNode, setHoveredNode] = useState<string | null>(null);
  const [agentUsage, setAgentUsage] = useState(() => readGraphAgentUsage());
  const [suggestedArtifacts, setSuggestedArtifacts] = useState<api.DreamArtifact[]>([]);
  const loadSources = useCallback(async () => {
    try {
      const nextSources = await api.listSources();
      setSources(nextSources);
    } catch (e) {
      toast.error(formatUserError(t('knowledge.sources'), e));
    }
  }, [t]);

  const loadGraphSuggestions = useCallback(async () => {
    try {
      const artifacts = await api.listDreamArtifacts({ status: 'pending', limit: 80 });
      setSuggestedArtifacts(artifacts.filter((artifact) =>
        artifact.kind === 'graph_relation_candidate' || artifact.kind === 'entity_merge_candidate',
      ));
    } catch {
      setSuggestedArtifacts([]);
    }
  }, []);

  useEffect(() => {
    void loadSources();
  }, [loadSources]);

  useEffect(() => {
    setHoveredNode(null);
    setSelectedNodeId(focusId || graph?.matchedNodeIds?.[0] || null);
    setSelectedBundleId(null);
    setManualNodePositions({});
  }, [focusId, graph]);
  useEffect(() => {
    void loadGraphSuggestions();
  }, [loadGraphSuggestions]);

  useEffect(() => {
    const syncUsage = () => setAgentUsage(readGraphAgentUsage());
    window.addEventListener(GRAPH_AGENT_USAGE_EVENT, syncUsage as EventListener);
    window.addEventListener('storage', syncUsage);
    return () => {
      window.removeEventListener(GRAPH_AGENT_USAGE_EVENT, syncUsage as EventListener);
      window.removeEventListener('storage', syncUsage);
    };
  }, []);

  const selectedSource = sources.find((source) => source.id === selectedSourceId) ?? null;
  const trimmedPathPrefix = pathPrefix.trim();
  const trimmedSearchText = searchText.trim();
  const bundleAnchorNodeId = selectedBundleId?.split('::')[0] ?? null;
  const anchorNodeId = focusId || selectedNodeId || bundleAnchorNodeId || graph?.matchedNodeIds?.[0] || pickDefaultNodeId(graph?.nodes ?? [], graph?.edges ?? []);
  const legacyAnchor = graph?.matchedNodeIds ? null : anchorNodeId;
  const legacyBundle = graph?.matchedNodeIds ? null : selectedBundleId;
  const visibleGraph = useMemo(
    () => buildVisibleGraph(graph, trimmedSearchText, graphMode, legacyAnchor, legacyBundle, maxVisibleNodes),
    [legacyAnchor, graph, graphMode, maxVisibleNodes, legacyBundle, trimmedSearchText],
  );
  const visibleNodes = visibleGraph.nodes;
  const visibleEdges = visibleGraph.edges;
  const visibleRelationBundles = useMemo(() => buildRelationBundles(visibleEdges), [visibleEdges]);
  const neighbors = useMemo(() => {
    if (!hoveredNode || !visibleNodes.some(node => node.id === hoveredNode)) return null;
    const connected = new Set([hoveredNode]);
    for (const edge of visibleEdges) {
      if (edge.source === hoveredNode) connected.add(edge.target);
      if (edge.target === hoveredNode) connected.add(edge.source);
    }
    return connected;
  }, [hoveredNode, visibleEdges, visibleNodes]);

  const layoutAnchor = graphMode === 'focus' ? anchorNodeId : null;
  const [layout, setLayout] = useState<{ graph: typeof visibleGraph; nodes: PositionedNode[] }>();
  useEffect(() => {
    if (!visibleNodes.length) return;
    const args: Parameters<typeof computeLayout> = [visibleNodes, visibleEdges, graphMode, layoutAnchor];
    let worker: Worker | undefined;
    const fallback = () => setLayout({ graph: visibleGraph, nodes: computeLayout(...args) });
    try {
      worker = new Worker(new URL('./graphLayout.worker.ts', import.meta.url), { type: 'module' });
      worker.onmessage = (event: MessageEvent<PositionedNode[]>) => {
        setLayout({ graph: visibleGraph, nodes: event.data });
        worker?.terminate();
      };
      worker.onerror = () => { worker?.terminate(); fallback(); };
      worker.postMessage(args);
    } catch { fallback(); }
    return () => { worker?.terminate(); };
  }, [layoutAnchor, graphMode, visibleEdges, visibleNodes, visibleGraph]);
  const computedLayout = layout?.graph === visibleGraph ? layout.nodes : [];
  const positionedNodes = useMemo(
    () => computedLayout.map((node) => {
      const manualPosition = manualNodePositions[manualNodePositionKey(graphMode, node.id)];
      return manualPosition ? { ...node, ...manualPosition } : node;
    }),
    [computedLayout, graphMode, manualNodePositions],
  );
  const graphViewBox = useMemo(() => computeGraphViewBox(positionedNodes, graphMode), [graphMode, positionedNodes]);
  const nodeById = useMemo(() => new Map(positionedNodes.map((node) => [node.id, node])), [positionedNodes]);
  const suggestedGraphArtifacts = useMemo(
    () => buildSuggestedGraphArtifacts(suggestedArtifacts),
    [suggestedArtifacts],
  );
  const visibleSuggestedGraphArtifacts = useMemo(
    () => suggestedGraphArtifacts.filter((artifact) =>
      nodeById.has(artifact.sourceEntityId) && nodeById.has(artifact.targetEntityId),
    ),
    [nodeById, suggestedGraphArtifacts],
  );
  const bundleById = useMemo(
    () => new Map(visibleRelationBundles.map((bundle) => [bundle.id, bundle])),
    [visibleRelationBundles],
  );
  const nodeLabelById = useMemo(
    () => new Map((graph?.nodes ?? []).map((node) => [node.id, node.label])),
    [graph],
  );
  const selectedNode = useMemo(() => {
    if (selectedBundleId) return null;
    if (!selectedNodeId) return nodeById.get(anchorNodeId ?? '') ?? positionedNodes[0] ?? null;
    return nodeById.get(selectedNodeId) ?? positionedNodes[0] ?? null;
  }, [nodeById, positionedNodes, selectedBundleId, selectedNodeId, anchorNodeId]);
  const selectedBundle = selectedBundleId ? bundleById.get(selectedBundleId) ?? null : null;
  const selectedNodeEdges = useMemo(() => {
    if (!selectedNode) return [];
    return visibleEdges.filter((edge) => edge.source === selectedNode.id || edge.target === selectedNode.id);
  }, [selectedNode, visibleEdges]);
  const selectedNeighbors = useMemo(() => new Set(selectedNodeEdges.flatMap(edge =>
    [edge.source, edge.target])), [selectedNodeEdges]);
  const selectedNodeBundles = useMemo(() => {
    if (!selectedNode) return [];
    return visibleRelationBundles.filter((bundle) => bundle.source === selectedNode.id || bundle.target === selectedNode.id);
  }, [selectedNode, visibleRelationBundles]);
  const selectedBundleNodeIds = useMemo(() => {
    if (!selectedBundle) return new Set<string>();
    return new Set([selectedBundle.source, selectedBundle.target]);
  }, [selectedBundle]);
  const selectedGraphContext = useMemo(() => {
    if (selectedBundle) {
      if (selectedBundle.edges.some(edge => edge.evidenceSource === 'index' || edge.evidenceSource?.startsWith('legacy_'))) return null;
      const anchor = nodeById.get(selectedBundle.source) ?? nodeById.get(selectedBundle.target) ?? null;
      if (!anchor) return null;
      const sourceLabel = nodeLabelById.get(selectedBundle.source) ?? selectedBundle.source;
      const targetLabel = nodeLabelById.get(selectedBundle.target) ?? selectedBundle.target;
      return buildGraphAgentContext({
        sourceId: selectedSourceId || null,
        sourceLabel: selectedSource ? shortPath(selectedSource.rootPath) : null,
        pathPrefix: trimmedPathPrefix || null,
        scopeLabel: graph?.scopeLabel ?? null,
        node: anchor,
        edges: selectedBundle.edges,
        nodeLabelById,
        focusKind: 'bundle',
        focusLabel: `${sourceLabel} ${relationArrow(selectedBundle.direction)} ${targetLabel}`,
      });
    }
    if (!selectedNode || selectedNode.legacy || isIndexKind(selectedNode.entityType)) return null;
    return buildGraphAgentContext({
      sourceId: selectedSourceId || null,
      sourceLabel: selectedSource ? shortPath(selectedSource.rootPath) : null,
      pathPrefix: trimmedPathPrefix || null,
      scopeLabel: graph?.scopeLabel ?? null,
      node: selectedNode,
      edges: graph?.edges.filter((edge) => edge.evidenceSource !== 'index' && !edge.evidenceSource?.startsWith('legacy_') && (edge.source === selectedNode.id || edge.target === selectedNode.id)) ?? [],
      nodeLabelById,
    });
  }, [graph, nodeById, nodeLabelById, selectedBundle, selectedNode, selectedSource, selectedSourceId, trimmedPathPrefix]);
  const agentUsedNodeIds = useMemo(
    () => new Set(agentUsage?.usedGraphNodes.map((node) => node.id) ?? []),
    [agentUsage],
  );
  const agentUsedEdgeIds = useMemo(
    () => new Set(agentUsage?.usedGraphEdges.map((edge) => edge.id) ?? []),
    [agentUsage],
  );
  const agentUsedBundleIds = useMemo(() => {
    const ids = new Set(agentUsage?.usedGraphBundles?.map((bundle) => bundle.id) ?? []);
    for (const bundle of visibleRelationBundles) {
      if (bundle.edges.some((edge) => agentUsedEdgeIds.has(edge.id))) {
        ids.add(bundle.id);
      }
    }
    return ids;
  }, [agentUsage, agentUsedEdgeIds, visibleRelationBundles]);
  const hasActiveGraphFilters = Boolean(
    selectedSourceId || trimmedPathPrefix || entityFilter || focusId || options.layer !== 'all' || relationFilter || trimmedSearchText,
  );
  const totalGraphNodes = graph?.totalNodes ?? graph?.nodes.length ?? 0;
  const totalGraphEdges = graph?.totalEdges ?? graph?.edges.length ?? 0;
  const hiddenNodeCount = Math.max(visibleGraph.hiddenNodeCount, totalGraphNodes - visibleNodes.length);
  const graphScopeLabel = selectedSource
    ? `${shortPath(selectedSource.rootPath)}${trimmedPathPrefix ? ` / ${trimmedPathPrefix}` : ''}`
    : trimmedPathPrefix
      ? `${t('knowledge.allSources')} / ${trimmedPathPrefix}`
      : t('knowledge.allSources');
  const emptyGraphTitle = hasActiveGraphFilters ? t('knowledge.noGraphMatches') : t('knowledge.noGraph');
  const emptyGraphDescription = hasActiveGraphFilters
    ? t('knowledge.noGraphFilteredDescription')
    : t('knowledge.noGraphDescription');

  const persistSelectedGraphContext = useCallback(() => {
    if (!selectedGraphContext) return null;
    saveGraphAgentContext(selectedGraphContext);
    toast.success(t('knowledge.graphContextReady'));
    return selectedGraphContext;
  }, [selectedGraphContext, t]);

  const handleUseAsContext = useCallback(() => {
    persistSelectedGraphContext();
  }, [persistSelectedGraphContext]);

  const handleAskAgent = useCallback(() => {
    const context = persistSelectedGraphContext();
    if (!context) return;
    navigate('/chat', {
      state: {
        sourceIds: context.sourceId ? [context.sourceId] : [],
        collectionContext: buildGraphCollectionContext(context),
      },
    });
  }, [navigate, persistSelectedGraphContext]);

  const handleSelectNode = (id:string) => {
    setSelectedNodeId(id); setSelectedBundleId(null); setInspector(true);
    page.focus(id);
  };
  const handleSelectBundle = (bundleId:string) => {
    setSelectedBundleId(bundleId); setSelectedNodeId(null); setInspector(true);
  };

  const dragFrame = useRef<number | null>(null);
  const pendingPoint = useRef<{ key: string; x: number; y: number } | null>(null);
  const applyDrag = useCallback(() => {
    dragFrame.current = null;
    const point = pendingPoint.current;
    pendingPoint.current = null;
    if (point) setManualNodePositions(current => ({ ...current, [point.key]: { x: point.x, y: point.y } }));
  }, []);
  useEffect(() => () => { if (dragFrame.current !== null) cancelAnimationFrame(dragFrame.current); }, []);
  const getSvgPoint = useCallback((event: ReactPointerEvent) => {
    const svg = graphSvgRef.current;
    if (!svg) return null;
    const matrix = svg.getScreenCTM();
    if (!matrix) return null;
    const point = svg.createSVGPoint();
    point.x = event.clientX;
    point.y = event.clientY;
    return point.matrixTransform(matrix.inverse());
  }, []);

  const handleNodePointerDown = useCallback((event: ReactPointerEvent<SVGGElement>, nodeId: string) => {
    if (event.button !== 0) return;
    event.stopPropagation();
    event.currentTarget.setPointerCapture(event.pointerId);
    dragStateRef.current = {
      nodeId,
      pointerId: event.pointerId,
      startClientX: event.clientX,
      startClientY: event.clientY,
      moved: false,
    };
    setDraggingNodeId(nodeId);
  }, []);

  const handleGraphPointerMove = useCallback((event: ReactPointerEvent<SVGSVGElement>) => {
    const dragState = dragStateRef.current;
    if (!dragState || dragState.pointerId !== event.pointerId) return;

    const movedDistance = Math.hypot(event.clientX - dragState.startClientX, event.clientY - dragState.startClientY);
    if (movedDistance < DRAG_MOVE_THRESHOLD && !dragState.moved) return;

    dragState.moved = true;
    event.preventDefault();
    const point = getSvgPoint(event);
    const node = nodeById.get(dragState.nodeId);
    if (!point || !node) return;

    const margin = node.radius + 38;
    const x = Math.min(VIEWBOX_WIDTH - margin, Math.max(margin, point.x));
    const y = Math.min(VIEWBOX_HEIGHT - margin, Math.max(margin, point.y));
    const key = manualNodePositionKey(graphMode, dragState.nodeId);
    pendingPoint.current = { key, x, y };
    dragFrame.current ??= requestAnimationFrame(applyDrag);
  }, [applyDrag, getSvgPoint, graphMode, nodeById]);

  const finishGraphDrag = useCallback((event: ReactPointerEvent<SVGSVGElement>) => {
    const dragState = dragStateRef.current;
    if (!dragState || dragState.pointerId !== event.pointerId) return;

    if (dragState.moved) {
      suppressClickNodeRef.current = dragState.nodeId;
      window.setTimeout(() => {
        if (suppressClickNodeRef.current === dragState.nodeId) {
          suppressClickNodeRef.current = null;
        }
      }, 0);
    }

    if (dragFrame.current !== null) cancelAnimationFrame(dragFrame.current);
    applyDrag();
    dragStateRef.current = null;
    setDraggingNodeId(null);
  }, [applyDrag]);

  // Dense co-occurrence cliques can contain tens of thousands of paths. Keep
  // local spokes and every selected connection. Reading view lists all bundles.
  const dense = visibleEdges.length > visibleNodes.length * 4;
  const matchesOnPage = useMemo(() => new Set(graph?.matchedNodeIds ?? []), [graph]);
  const canvasBundles = useMemo(() => {
    if (!dense) return visibleRelationBundles;
    const active = trimmedSearchText || entityFilter || relationFilter;
    const rank = (bundle: KnowledgeGraphRelationBundle) =>
      Number(matchesOnPage.has(bundle.source)) + Number(matchesOnPage.has(bundle.target));
    const ordered = active ? [...visibleRelationBundles].sort((a,b) => rank(b) - rank(a)) : visibleRelationBundles;
    const sampled = new Map<string,number>();
    return ordered.filter(bundle => {
      const a = sampled.get(bundle.source) ?? 0, b = sampled.get(bundle.target) ?? 0;
      const focal = selectedNode?.id;
      if (a >= 2 && b >= 2 && bundle.id !== selectedBundleId && !agentUsedBundleIds.has(bundle.id)
        && bundle.source !== focal && bundle.target !== focal) return false;
      sampled.set(bundle.source, a + 1); sampled.set(bundle.target, b + 1);
      return true;
    });
  }, [dense, visibleRelationBundles, selectedNode?.id, selectedBundleId, agentUsedBundleIds, matchesOnPage, trimmedSearchText, entityFilter, relationFilter]);
  const drawnEdges = readingView ? visibleEdges.length : canvasBundles.reduce((count,bundle) => count + bundle.edges.length,0);
  const highlighted = useMemo(() => {
    const ids = new Set(agentUsedNodeIds);
    if (trimmedSearchText || entityFilter) for (const id of matchesOnPage) ids.add(id);
    if (selectedNeighbors.size < 20) for (const id of selectedNeighbors) ids.add(id);
    if (neighbors) for (const id of neighbors) ids.add(id);
    if (selectedBundle) { ids.add(selectedBundle.source); ids.add(selectedBundle.target); }
    return ids;
  }, [agentUsedNodeIds, trimmedSearchText, entityFilter, matchesOnPage, neighbors, selectedBundle, selectedNeighbors]);
  const labels = useMemo(() => placeLabels(positionedNodes, selectedNode?.id ?? null, hoveredNode, highlighted, graphViewBox),
    [positionedNodes, selectedNode, hoveredNode, highlighted, graphViewBox]);
  const matches = graph?.matchedNodes ?? totalGraphNodes;
  const matchEnd = Math.min(matches, offset + maxVisibleNodes);
  const resetFilters = () => {
    page.reset(); setSelectedNodeId(null); setSelectedBundleId(null); setManualNodePositions({});
    setReadingView(false); setShowExpandedRelations(false);
  };
  const setMode = (mode:GraphMode) => page.changeMode(mode, selectedNode?.id ?? selectedBundle?.source);
  const content = (
    <div className="kg-workspace" data-inspector={inspector} data-dense={dense}>
      <GraphFilters options={options} refine={page.refine} graph={page.catalog} sources={sources} loading={loading}
        refresh={() => { void loadSources(); void loadGraph(); void loadGraphSuggestions(); }}
        reset={resetFilters} fullscreen={fullscreen} toggleFullscreen={() => setFullscreen(current => !current)}
        inspector={inspector} toggleInspector={() => setInspector(current => !current)}/>
      <div className="kg-layout">
        <section className="kg-scene">
          <header className="kg-scene-head">
            {page.canGoBack && <Button variant="ghost" size="sm" aria-label={t('browser.back')}
              icon={<ArrowLeft size={15}/>} onClick={page.back}>{t('browser.back')}</Button>}
            <div className="kg-title" title={graphScopeLabel}>
              <Network size={16} className="block shrink-0 text-accent"/>
              {t('knowledge.relationshipGraph')}
            </div>
            <div className="kg-switch" role="group" aria-label={t('knowledge.graphViewMode')}>
              {(['focus', 'overview', 'atlas'] as GraphMode[]).map(mode => <button key={mode} type="button"
                aria-pressed={graphMode === mode} className={graphMode === mode ? 'bg-accent-subtle' : ''}
                disabled={mode === 'focus' && !selectedNode && !selectedBundle}
                onClick={() => setMode(mode)}>{graphModeLabel(mode,t)}</button>)}
            </div>
            <div className="kg-tools">
              <Button variant={readingView ? 'secondary' : 'ghost'} size="sm"
                icon={<Rows3 size={15}/>} onClick={() => setReadingView(value => !value)}
                aria-pressed={readingView}>{t(readingView ? 'knowledge.mapView' : 'knowledge.readingView')}</Button>
              {!readingView && <Button variant="ghost" size="sm" iconOnly
                title={t(showExpandedRelations ? 'knowledge.bundleRelations' : 'knowledge.expandRelations')}
                aria-label={t(showExpandedRelations ? 'knowledge.bundleRelations' : 'knowledge.expandRelations')}
                aria-pressed={showExpandedRelations} icon={<Waypoints size={16}/>}
                onClick={() => setShowExpandedRelations(value => !value)}/>}
            </div>
          </header>
          {loading || (visibleNodes.length > 0 && !positionedNodes.length) ? (
            <div className="kg-centered" role="status"><Loader2 size={18} className="animate-spin text-accent"/>{t('common.loading')}</div>
          ) : graphError ? (
            <div role="alert"><EmptyState icon={<Network size={30}/>} title={t('knowledge.relationshipGraph')}
              description={graphError} action={{label:t('common.retry'), onClick:() => void loadGraph()}}/></div>
          ) : positionedNodes.length === 0 ? (
            <EmptyState icon={<Network size={32}/>} title={emptyGraphTitle} description={emptyGraphDescription}
              action={hasActiveGraphFilters ? { label: t('knowledge.clearGraphFilters'), onClick:resetFilters } : undefined}/>
          ) : readingView ? (
            <KnowledgeRelationList bundles={visibleRelationBundles} nodes={nodeById} selectedId={selectedBundleId} onSelect={handleSelectBundle} />
          ) : (
            <GraphViewport key={page.key + graphMode} svgRef={graphSvgRef} bounds={graphViewBox} onMove={handleGraphPointerMove} onFinish={finishGraphDrag}>
                <defs>
                  <radialGradient id="knowledge-canvas-glow" cx="50%" cy="48%" r="62%">
                    <stop offset="0%" stopColor="var(--graph-canvas-glow-center)" />
                    <stop offset="54%" stopColor="var(--graph-canvas-glow-mid)" />
                    <stop offset="100%" stopColor="var(--graph-canvas-glow-edge)" />
                  </radialGradient>
                  <filter id="knowledge-node-frost" x="-90%" y="-90%" width="280%" height="280%" colorInterpolationFilters="sRGB">
                    <feTurbulence type="fractalNoise" baseFrequency="1.1" numOctaves="2" seed="9" result="noise" />
                    <feColorMatrix
                      in="noise"
                      type="matrix"
                      values="0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0.034 0.1144 0.0115 0 0"
                      result="grain-mask"
                    />
                    <feFlood floodColor="var(--graph-node-frost)" result="grain-color" />
                    <feComposite in="grain-color" in2="grain-mask" operator="in" result="grain" />
                    <feComposite in="grain" in2="SourceAlpha" operator="in" result="masked-grain" />
                    <feBlend in="SourceGraphic" in2="masked-grain" mode="screen" result="frosted" />
                    <feDropShadow
                      in="frosted"
                      dx="0"
                      dy="4"
                      stdDeviation="5"
                      floodColor="var(--graph-shadow-color)"
                      floodOpacity="var(--graph-shadow-opacity)"
                    />
                  </filter>
                  <filter id="knowledge-node-glow" x="-120%" y="-120%" width="340%" height="340%">
                    <feGaussianBlur stdDeviation="4" result="blur" />
                    <feMerge>
                      <feMergeNode in="blur" />
                      <feMergeNode in="SourceGraphic" />
                    </feMerge>
                  </filter>
                  <filter id="knowledge-transfer-soften" x="-160%" y="-220%" width="420%" height="540%">
                    <feGaussianBlur stdDeviation="1.6" result="blur" />
                    <feMerge>
                      <feMergeNode in="blur" />
                      <feMergeNode in="SourceGraphic" />
                    </feMerge>
                  </filter>
                  <filter id="knowledge-transfer-glow" x="-180%" y="-180%" width="460%" height="460%">
                    <feGaussianBlur stdDeviation="2.4" result="blur" />
                    <feMerge>
                      <feMergeNode in="blur" />
                      <feMergeNode in="SourceGraphic" />
                    </feMerge>
                  </filter>
                  <filter id="knowledge-label-shadow" x="-30%" y="-80%" width="160%" height="260%">
                    <feDropShadow
                      dx="0"
                      dy="4"
                      stdDeviation="4"
                      floodColor="var(--graph-shadow-color)"
                      floodOpacity="var(--graph-shadow-opacity)"
                    />
                  </filter>
                  {Object.values(RELATION_CATEGORY_STYLE).map((style) => (
                    <marker
                      key={style.id}
                      id={`knowledge-edge-arrow-${style.id}`}
                      markerWidth="9"
                      markerHeight="9"
                      refX="6"
                      refY="2.5"
                      orient="auto-start-reverse"
                      markerUnits="strokeWidth"
                    >
                      <path d="M0,0 L0,5 L6,2.5 z" fill={style.color} />
                    </marker>
                  ))}
                </defs>
                <rect x="-2000" y="-2000" width="5000" height="5000" fill="url(#knowledge-canvas-glow)" className="pointer-events-none"/>
                <pattern id="kg-dots" width="23" height="23" patternUnits="userSpaceOnUse">
                  <circle cx="6" cy="6" r="0.95" fill="var(--color-text-tertiary)" opacity="0.19"/>
                </pattern>
                <rect x="-2000" y="-2000" width="5000" height="5000" fill="url(#kg-dots)" className="pointer-events-none"/>
                {visibleSuggestedGraphArtifacts.length > 0 && (
                  <g>
                    {visibleSuggestedGraphArtifacts.map((artifact) => {
                      const source = nodeById.get(artifact.sourceEntityId);
                      const target = nodeById.get(artifact.targetEntityId);
                      if (!source || !target) return null;
                      const path = edgePath(source, target, artifact.kind === 'entity_merge_candidate' ? 18 : -18);
                      const midpoint = bundleMidpoint(source, target);
                      const color = artifact.kind === 'entity_merge_candidate' ? 'var(--color-accent)' : 'var(--color-info)';
                      const label = artifact.kind === 'entity_merge_candidate'
                        ? t('knowledge.graphSuggestionMerge')
                        : relationLabel(artifact.relationType, t);
                      return (
                        <g
                          key={artifact.id}
                          role="button"
                          tabIndex={0}
                          onClick={onOpenInsights}
                          onKeyDown={(event) => {
                            if (event.key === 'Enter' || event.key === ' ') onOpenInsights?.();
                          }}
                          className="cursor-pointer"
                        >
                          <title>{artifact.title}</title>
                          <path
                            d={path}
                            fill="none"
                            stroke={color}
                            strokeWidth="1.7"
                            strokeDasharray="8 7"
                            opacity="0.88"
                            className="kg-edge-line"
                          />
                          <g transform={`translate(${midpoint.x - 50} ${midpoint.y - 36})`}>
                            <rect
                              width="100"
                              height="24"
                              rx="7"
                              fill="var(--graph-suggestion-background)"
                              stroke={color}
                              strokeOpacity="0.45"
                            />
                            <text x="50" y="16" textAnchor="middle" fill={color} className="text-[10px] font-semibold">
                              {label.slice(0, 14)}
                            </text>
                          </g>
                        </g>
                      );
                    })}
                  </g>
                )}

                <g>
                  {canvasBundles.map((bundle, bundleIndex) => {
                    const source = nodeById.get(bundle.source);
                    const target = nodeById.get(bundle.target);
                    if (!source || !target) return null;
                    const style = RELATION_CATEGORY_STYLE[bundle.category];
                    const directlySelected = selectedBundle?.id === bundle.id;
                    const connectedToSelectedNode = Boolean(selectedNode && (bundle.source === selectedNode.id || bundle.target === selectedNode.id));
                    const neighboring = hoveredNode ? bundle.source === hoveredNode || bundle.target === hoveredNode : connectedToSelectedNode;
                    const selected = directlySelected || neighboring;
                    const agentUsed = agentUsedBundleIds.has(bundle.id);
                    const midpoint = bundleMidpoint(source, target);
                    const bundleLabel = `${source.label} ${relationArrow(bundle.direction)} ${target.label}, ${bundle.relationCount} ${t('knowledge.edges').toLowerCase()}`;
                    const path = edgePath(source, target);
                    const showRelationBadge = directlySelected || (canvasBundles.length < 30 && (agentUsed || bundle.relationCount > 1));
                    const pulsing = directlySelected || (canvasBundles.length < 32 && (agentUsed || neighboring));
                    const bundleWaveDuration = directlySelected || agentUsed ? '2.6s' : '3.4s';
                    const bundleWaveBegin = `${(bundleIndex % 7) * 0.42}s`;
                    const bundleDash = bundle.edges.every(edge => edge.evidenceSource?.startsWith('legacy_')) ? '1 4'
                      : bundle.edges.every(edge => edge.evidenceSource === 'cooccurrence') ? '3 5'
                        : bundle.edges.every(edge => edge.evidenceSource === 'index') ? undefined : style.dash;
                    const selectBundle = () => {
                      handleSelectBundle(bundle.id);
                    };
                    return (
                      <g
                        key={bundle.id}
                        role="button"
                        tabIndex={0}
                        aria-label={bundleLabel}
                        onClick={selectBundle}
                        onKeyDown={(event) => {
                          if (event.key === 'Enter' || event.key === ' ') selectBundle();
                        }}
                        className={`cursor-pointer outline-none transition-opacity ${neighbors
                          ? bundle.source === hoveredNode || bundle.target === hoveredNode ? 'opacity-100' : 'opacity-20'
                          : selected || agentUsed ? 'opacity-100' : 'opacity-80'}`}
                      >
                        <title>{bundleLabel} · {bundle.relationTypes.map(kind => relationLabel(kind,t)).join(', ')}</title>
                        <path d={path} fill="none" stroke="transparent" strokeWidth={8} pointerEvents="stroke"/>
                        {showExpandedRelations ? (
                          bundle.edges.map((edge, index) => {
                            const edgeSource = nodeById.get(edge.source);
                            const edgeTarget = nodeById.get(edge.target);
                            if (!edgeSource || !edgeTarget) return null;
                            const edgeStyle = RELATION_CATEGORY_STYLE[relationCategory([edge.relationType])];
                            const expandedPath = edgePath(edgeSource, edgeTarget, relationOffset(index, bundle.edges.length));
                            const edgePulsing = directlySelected || (canvasBundles.length < 32 && (selected || agentUsedEdgeIds.has(edge.id)));
                            const edgeWaveDuration = directlySelected || agentUsedEdgeIds.has(edge.id) ? '2.6s' : '3.4s';
                            const edgeWaveBegin = `${(index % 6) * 0.42}s`;
                            const dash = (edge.evidenceSource === 'cooccurrence' || edge.evidenceSource?.startsWith('legacy_')) ? '3 5' : edgeStyle.dash;
                            return (
                              <g key={edge.id}>
                                <path
                                  d={expandedPath}
                                  fill="none"
                                  className="kg-edge-line"
                                  stroke={agentUsedEdgeIds.has(edge.id) ? 'var(--color-warning)' : edgeStyle.color}
                                  strokeWidth={selected ? 1.25 : agentUsedEdgeIds.has(edge.id) ? 1.15 : 0.9}
                                  opacity={selected || agentUsedEdgeIds.has(edge.id) ? 0.95 : 0.76}
                                  strokeDasharray={dash}
                                  markerEnd={isUndirectedRelationType(edge.relationType) ? undefined : `url(#knowledge-edge-arrow-${edgeStyle.id})`}
                                />
                                {edgePulsing && (
                                  <g className="kg-edge-transfer" style={{ color: edgeStyle.color }}>
                                    <animateMotion dur={edgeWaveDuration} begin={edgeWaveBegin} repeatCount="indefinite" path={expandedPath} rotate="auto" />
                                    <animate
                                      attributeName="opacity"
                                      values="0;1;1;0"
                                      keyTimes="0;0.08;0.88;1"
                                      dur={edgeWaveDuration}
                                      begin={edgeWaveBegin}
                                      repeatCount="indefinite"
                                    />
                                    <path
                                      d="M 2.6 0 C 1.2 -1.6 -3 -2.8 -10 -2 C -16 -1.2 -22 -0.4 -22 0 C -22 0.4 -16 1.2 -10 2 C -3 2.8 1.2 1.6 2.6 0 Z"
                                      className="kg-edge-comet"
                                    />
                                    <circle r="1.05" className="kg-edge-comet-core" />
                                  </g>
                                )}
                              </g>
                            );
                          })
                        ) : (
                          <>
                            <path
                              d={path}
                              fill="none"
                              className="kg-edge-line"
                              stroke={agentUsed ? 'var(--color-warning)' : selected ? 'var(--color-accent)' : style.color}
                              strokeWidth={selected ? 1.6 : agentUsed ? 1.4 : 0.8 + Math.min(1, bundle.strongestStrength) * 0.45}
                              opacity={selected || agentUsed ? 0.93 : dense ? 0.44 : 0.74}
                              strokeDasharray={bundleDash}
                              markerStart={bundle.direction === 'bidirectional' ? `url(#knowledge-edge-arrow-${style.id})` : undefined}
                              markerEnd={bundle.direction !== 'undirected' ? `url(#knowledge-edge-arrow-${style.id})` : undefined}
                            />
                            {pulsing && (
                              <g className="kg-edge-transfer" style={{ color: agentUsed ? 'var(--color-warning)' : style.color }}>
                                <animateMotion
                                  dur={bundleWaveDuration}
                                  begin={bundleWaveBegin}
                                  repeatCount="indefinite"
                                  path={path}
                                  rotate="auto"
                                />
                                <animate
                                  attributeName="opacity"
                                  values="0;1;1;0"
                                  keyTimes="0;0.08;0.88;1"
                                  dur={bundleWaveDuration}
                                  begin={bundleWaveBegin}
                                  repeatCount="indefinite"
                                />
                                <path
                                  d="M 2.8 0 C 1.4 -1.7 -3.2 -3 -10.5 -2.2 C -17 -1.3 -23.5 -0.4 -23.5 0 C -23.5 0.4 -17 1.3 -10.5 2.2 C -3.2 3 1.4 1.7 2.8 0 Z"
                                  className="kg-edge-comet"
                                />
                                <circle r="1.15" className="kg-edge-comet-core" />
                              </g>
                            )}
                          </>
                        )}
                        {showRelationBadge && (
                          <g transform={`translate(${midpoint.x - 48} ${midpoint.y - 13})`}>
                            <rect width="96" height="26" rx="7" className="fill-surface-0 stroke-border" />
                            <text x="24" y="17" textAnchor="middle" fill={style.color} className="text-[11px] font-semibold">
                              {bundle.relationCount}
                            </text>
                            <text x="62" y="17" textAnchor="middle" className="fill-text-secondary text-[10px]">
                              {selected ? relationLabel(bundle.relationTypes[0], t).slice(0, 11) : relationCategoryLabel(bundle.category, t).slice(0, 10)}
                            </text>
                          </g>
                        )}
                      </g>
                    );
                  })}
                </g>

                <g>
                  {positionedNodes.map((node) => {
                    const kind = nodeKind(node.entityType);
                    const selected = selectedNode?.id === node.id;
                    const agentUsed = agentUsedNodeIds.has(node.id);
                    const muted = neighbors ? !neighbors.has(node.id)
                      : selectedBundle ? !selectedBundleNodeIds.has(node.id) && !agentUsed : false;
                    const r = node.radius;
                    const adjacent = neighbors ? neighbors.has(node.id) : selectedNeighbors.has(node.id);
                    const match = (trimmedSearchText || entityFilter || relationFilter) && matchesOnPage.has(node.id);
                    const core = { fill:kind.color, stroke:adjacent ? 'var(--color-text-primary)' : match ? 'var(--color-accent)' : kind.color, className:'kg-node-core',
                      strokeDasharray:node.legacy ? '2 2' : undefined, fillOpacity:node.legacy ? 0.32 : 0.96, opacity:muted ? 0.72 : 0.94, strokeWidth:selected || match ? 2 : 1.15 };
                    return (
                      <g
                        key={node.id}
                        role="button"
                        tabIndex={0}
                        onPointerEnter={event => { if (event.pointerType === 'mouse') setHoveredNode(node.id); }}
                        onPointerLeave={() => setHoveredNode(null)}
                        onFocus={() => setHoveredNode(node.id)}
                        onBlur={() => setHoveredNode(null)}
                        onPointerDown={(event) => handleNodePointerDown(event, node.id)}
                        onClick={(event) => {
                          if (suppressClickNodeRef.current === node.id) {
                            event.preventDefault();
                            event.stopPropagation();
                            suppressClickNodeRef.current = null;
                            return;
                          }
                          handleSelectNode(node.id);
                        }}
                        onKeyDown={(event) => {
                          if (event.key === 'Enter' || event.key === ' ') {
                            handleSelectNode(node.id);
                          }
                        }}
                        aria-label={`${node.label}, ${entityTypeLabel(node.entityType, t)}`}
                        className={`kg-node outline-none transition-opacity ${draggingNodeId === node.id ? 'cursor-grabbing' : 'cursor-grab'} ${muted ? 'opacity-38' : 'opacity-100'}`}
                        style={{ touchAction: 'none' }}
                      >
                        <title>{node.label} · {entityTypeLabel(node.entityType,t)}{node.subtype && ' · ' + node.subtype}</title>
                        <circle
                          cx={node.x}
                          cy={node.y}
                          r={Math.max(positionedNodes.length > 80 ? 12 : 20, node.radius + 7)}
                          className="kg-node-hit fill-transparent"
                        />
                        <circle
                          cx={node.x}
                          cy={node.y}
                          r={node.radius + (selected ? 5 : agentUsed ? 4 : 0)}
                          fill={selected ? 'color-mix(in srgb, var(--color-accent) 10%, transparent)' : agentUsed ? 'color-mix(in srgb, var(--color-warning) 10%, transparent)' : 'transparent'}
                          stroke={selected ? 'var(--color-accent)' : agentUsed ? 'var(--color-warning)' : 'transparent'}
                          className={selected || agentUsed ? 'kg-node-shell' : undefined}
                          strokeWidth="1.4"
                        >
                          {(selected || agentUsed) && (
                            <>
                              <animate attributeName="opacity" values="0.72;0.16;0.72" dur="2.8s" repeatCount="indefinite" />
                            </>
                          )}
                        </circle>
                        {kind.shape === 'hexagon' ? <path {...core} transform={`translate(${node.x} ${node.y})`}
                          d={`M0 ${-r} L${r} ${-r/2} L${r} ${r/2} L0 ${r} L${-r} ${r/2} L${-r} ${-r/2} Z`}/>
                        : kind.shape === 'diamond' ? <rect {...core} x={node.x-r*0.75} y={node.y-r*0.75} width={r*1.5}
                          height={r*1.5} rx={1.5} transform={`rotate(45 ${node.x} ${node.y})`}/>
                        : kind.shape === 'square' ? <path {...core} transform={`translate(${node.x} ${node.y})`}
                          d={`M${-r*.8} ${-r} H${r*.24} L${r*.8} ${-r*.45} V${r} H${-r*.8} Z`} strokeLinejoin="round"/>
                        : <circle {...core} cx={node.x} cy={node.y} r={r}/>}
                      </g>
                    );
                  })}
                </g>
                {[...labels].map(([id,label]) =>
                  <g key={id} data-kg-label transform={`translate(${label.x} ${label.y})`} className="cursor-pointer"
                    onClick={() => handleSelectNode(id)} opacity={neighbors && !neighbors.has(id) ? 0.55 : 1}>
                    <rect width={label.width} height={label.height} rx={6} className="kg-label-chip"/>
                    <text x={label.width/2} y="14.5" textAnchor="middle"
                      className="fill-text-primary text-[11px] font-semibold">{label.text}</text>
                  </g>
                )}
            </GraphViewport>
          )}
          <footer className="kg-footer">
            <div className="kg-counts">
              <span>{visibleNodes.length}/{totalGraphNodes} {t('knowledge.nodes')}</span>
              {hiddenNodeCount > 0 && <span>{hiddenNodeCount} {t('knowledge.hiddenNodes')}</span>}
              <span>{!readingView && canvasBundles.length < visibleRelationBundles.length && canvasBundles.length + '/'}{visibleRelationBundles.length} {t('knowledge.relationBundles')}</span>
              <span>{drawnEdges}/{totalGraphEdges} {t('knowledge.edges')}</span>
              {agentUsedNodeIds.size > 0 && <span>{t('knowledge.agentUsedPath')} · {agentUsedNodeIds.size}</span>}
              {visibleSuggestedGraphArtifacts.length > 0 && <button type="button" className="text-accent" onClick={onOpenInsights}>
                {visibleSuggestedGraphArtifacts.length} {t('knowledge.graphSuggestions')}
              </button>}
            </div>
            <div className="kg-paging">
              <NexaSelect value={maxVisibleNodes} aria-label={t('knowledge.visibleBudget')} title={t('knowledge.visibleBudget')}
                onChange={event => page.page(0, Number(event.target.value))}>
                {NODE_BUDGET_OPTIONS.map(value => <option key={value} value={value}>{value}</option>)}
              </NexaSelect>
              {!!(offset || graph?.hasMore || graph?.matchedNodes != null) && <>
                <Button variant="ghost" size="sm" iconOnly aria-label={t('search.previous')} icon={<ChevronLeft size={15}/>}
                  disabled={loading || !offset} onClick={() => page.page(offset - maxVisibleNodes)}/>
                <span role="status" aria-label={t('search.results', {count:matches})}>
                  {matches ? offset + 1 : 0}–{matchEnd} / {matches}
                </span>
                <Button variant="ghost" size="sm" iconOnly aria-label={t('search.next')} icon={<ChevronRight size={15}/>}
                  disabled={loading || !graph?.hasMore} onClick={() => page.page(offset + maxVisibleNodes)}/>
              </>}
            </div>
          </footer>
        </section>
        {inspector && <aside className="kg-inspector" aria-label={t('knowledge.details')}>
          {selectedBundle ? (
            <RelationBundleDetail key={selectedBundle.id}
              bundle={selectedBundle}
              nodeById={nodeById}
              graphContext={selectedGraphContext}
              onFollow={handleSelectNode}
              onUseAsContext={handleUseAsContext}
              onAskAgent={handleAskAgent}
            />
          ) : selectedNode ? (
            <NodeDetail key={selectedNode.id} scopeId={selectedSourceId} focused={!!focusId}
              node={selectedNode}
              edges={selectedNodeEdges}
              bundles={selectedNodeBundles}
              nodeById={nodeById}
              onSelectBundle={handleSelectBundle}
              onFollow={handleSelectNode}
              onFocus={() => handleSelectNode(selectedNode.id)}
              graphContext={selectedGraphContext}
              onUseAsContext={handleUseAsContext}
              onAskAgent={handleAskAgent}
            />
          ) : (
            <EmptyState
              icon={<CircleDot size={32} />}
              title={t('knowledge.noNodeSelected')}
              description={t('knowledge.noNodeSelectedDescription')}
            />
          )}
        </aside>}
      </div>
    </div>
  );
  return fullscreen ? <Fullscreen close={() => setFullscreen(false)}>{content}</Fullscreen> : content;
}


interface InspectorProps {
  nodeById: Map<string, PositionedNode>;
  onFollow: (id:string) => void;
  graphContext: GraphAgentContext | null;
  onUseAsContext: () => void;
  onAskAgent: () => void;
}

function ContextActions({ graphContext, onAskAgent, onUseAsContext }: InspectorProps) {
  const {t} = useTranslation();
  if (!graphContext) return null;
  const estimate = graphContext.tokenEstimate;
  return <>
    <div className="kg-context-actions">
      <Button size="sm" icon={<MessageSquare size={13}/>} onClick={onAskAgent}>{t('knowledge.askAgent')}</Button>
      <Button variant="secondary" size="sm" icon={<PlusCircle size={13}/>} onClick={onUseAsContext}>{t('knowledge.useAsContext')}</Button>
    </div>
    <details className="kg-estimate">
      <summary>{t('knowledge.tokenEstimate')} · {estimate.savedPctEstimate}% {t('knowledge.tokenSavings')}</summary>
      {t('knowledge.graphIndex')} {formatCompactChars(estimate.graphIndexChars)} · {t('knowledge.rawEvidenceEstimate')} {formatCompactChars(estimate.rawRetrievalCharsEstimate)}
    </details>
  </>;
}

function NodeDetail({ node, edges, bundles, onSelectBundle, onFocus, focused, scopeId, ...props }: InspectorProps & {
  node: PositionedNode;
  edges: KnowledgeGraphEdge[];
  bundles: KnowledgeGraphRelationBundle[];
  onSelectBundle: (id:string) => void;
  onFocus: () => void;
  focused: boolean;
  scopeId: string;
}) {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const {icon:Icon,color} = nodeKind(node.entityType);
  const sourceId = scopeId || (node.entityType === 'source' ? node.id.slice(7) :
    node.entityType === 'document' ? node.documents[0]?.sourceId : null);
  const subtypes = node.subtypes?.length ? node.subtypes : node.subtype ? [node.subtype] : [];
  return <>
    <div className="kg-detail-title">
      <div style={{color}}><Icon size={19} className="block"/></div>
      <div className="min-w-0">
        <h3>{node.label}</h3>
        <p>{entityTypeLabel(node.entityType,t)}{subtypes.length > 0 && ' · ' + subtypes.join(' · ')}</p>
      </div>
    </div>
    <div className="kg-metrics">
      <span>{node.documentCount} {t('knowledge.documents')}</span>
      <span>{bundles.length} {t('knowledge.relationBundles')}</span>
      <span>{edges.length} {t('knowledge.edges')}</span>
    </div>
    {node.legacy && <p className="kg-caution">{t('knowledge.legacyHint')}</p>}
    {node.description && <p className="kg-description">{node.description}</p>}
    {!!node.aliases?.length && <p className="kg-secondary">{node.aliases.join(' · ')}</p>}
    <div className="kg-context-actions">
      {!focused && <Button variant="secondary" size="sm" icon={<Network size={13}/>} onClick={onFocus}>{t('knowledge.neighbors')}</Button>}
      <Button variant="ghost" size="sm" icon={<Search size={13}/>}
        onClick={() => navigate('/', {state:{query:node.entityType === 'source' ? '' : node.label, sourceIds:sourceId ? [sourceId] : []}})}>
        {t('nav.search')}
      </Button>
    </div>
    <ContextActions {...props}/>
    <section>
      <h4><BookOpen size={14}/>{t(node.legacy ? 'knowledge.legacyLink' : 'knowledge.evidenceDocuments')}</h4>
      {!node.documents.length && <p className="kg-secondary">{t('knowledge.noEvidenceDocuments')}</p>}
      {node.documents.map(doc => <div key={doc.documentId} className="kg-file">
        <FileBadge path={doc.path}/>
        <span title={doc.path}>{shortPath(doc.path) || doc.title}</span>
      </div>)}
    </section>
    <section>
      <h4><GitFork size={14}/>{t('knowledge.connectedRelations')}</h4>
      {!bundles.length && <p className="kg-secondary">{t('knowledge.noRelations')}</p>}
      {bundles.map(bundle => {
        const incoming = bundle.target === node.id;
        const otherId = incoming ? bundle.source : bundle.target;
        const other = props.nodeById.get(otherId);
        const arrow = bundle.direction === 'directed' && incoming ? '←' : relationArrow(bundle.direction);
        return <div key={bundle.id} className="kg-link">
          <button type="button" onClick={() => onSelectBundle(bundle.id)}>
            <span>{arrow} {other?.label ?? otherId}</span>
            <small>{bundle.relationTypes.map(type => relationLabel(type,t)).join(' · ')}</small>
          </button>
          <button type="button" title={t('knowledge.neighbors')} aria-label={t('knowledge.neighbors') + ' · ' + (other?.label ?? otherId)}
            onClick={() => props.onFollow(otherId)}><ChevronRight size={16}/></button>
        </div>;
      })}
    </section>
  </>;
}

function RelationBundleDetail({ bundle, ...props }: InspectorProps & {bundle:KnowledgeGraphRelationBundle}) {
  const {t} = useTranslation();
  const source = props.nodeById.get(bundle.source);
  const target = props.nodeById.get(bundle.target);
  return <>
    <div className="kg-detail-title">
      <div><ArrowLeftRight size={18}/></div>
      <div>
        <p>{t('knowledge.relationshipBundle')}</p>
        <h3>
          <button type="button" onClick={() => props.onFollow(bundle.source)}>{source?.label ?? bundle.source}</button>
          {' '}<span className="text-accent">{relationArrow(bundle.direction)}</span>{' '}
          <button type="button" onClick={() => props.onFollow(bundle.target)}>{target?.label ?? bundle.target}</button>
        </h3>
      </div>
    </div>
    <div className="kg-metrics">
      <span>{relationDirectionLabel(bundle.direction,t)}</span>
      <span>{relationCategoryLabel(bundle.category,t)}</span>
      <span>{bundle.relationCount} {t('knowledge.edges')}</span>
    </div>
    <ContextActions {...props}/>
    <section>
      <h4><GitFork size={14}/>{t('knowledge.relationsInBundle')}</h4>
      {bundle.edges.map(edge => {
        const legacy = edge.evidenceSource?.startsWith('legacy_');
        return <article key={edge.id} className="kg-relation">
          <div>{props.nodeById.get(edge.source)?.label ?? edge.source} <b>{relationLabel(edge.relationType,t)}</b>
            {' '}{isUndirectedRelationType(edge.relationType) ? '—' : '→'} {props.nodeById.get(edge.target)?.label ?? edge.target}</div>
          <p className="kg-secondary">{t(evidenceKind(edge))}
            {typeof edge.confidence === 'number' && ' · ' + Math.round(edge.confidence * 100) + '%'}
            {!!edge.evidenceCount && ' · ' + edge.evidenceCount + ' ' + t('knowledge.documents')}
          </p>
          {legacy && <p className="kg-caution">{t('knowledge.legacyHint')}</p>}
          {edge.evidenceSnippet && <blockquote>{edge.evidenceSnippet}</blockquote>}
          {edge.evidencePath ? <FileBadge path={edge.evidencePath}/> : <span>{edge.evidenceTitle || edge.evidenceTitles?.[0]}</span>}
          {!legacy && (edge.evidenceDocId || edge.evidencePath) && <CollectPassage documentId={edge.evidenceDocId ?? undefined}
            path={edge.evidencePath ?? undefined} quote={edge.evidenceSnippet ?? undefined}/>}
        </article>;
      })}
    </section>
  </>;
}
