import type { KnowledgeGraphNode, KnowledgeGraphEdge } from '../../types/knowledge';

export type GraphMode = 'focus' | 'overview' | 'atlas';

export type PositionedNode = KnowledgeGraphNode & {
  x: number;
  y: number;
  radius: number;
  degree: number;
  importance: number;
  rank: number;
};


export const VIEWBOX_WIDTH = 1000;
export const VIEWBOX_HEIGHT = 620;
const CENTER_X = VIEWBOX_WIDTH / 2;
const CENTER_Y = VIEWBOX_HEIGHT / 2;

export const ENTITY_CLUSTER_ANCHORS: Record<string, { x: number; y: number }> = {
  person: { x: 255, y: 185 },
  place: { x: 740, y: 190 },
  organization: { x: 270, y: 450 },
  event: { x: 735, y: 455 },
  concept: { x: 505, y: 318 },
  technology: { x: 510, y: 130 },
  other: { x: 510, y: 515 },
};


export function buildDegreeMap(edges: KnowledgeGraphEdge[]) {
  const degree = new Map<string, number>();
  for (const edge of edges) {
    degree.set(edge.source, (degree.get(edge.source) ?? 0) + 1);
    degree.set(edge.target, (degree.get(edge.target) ?? 0) + 1);
  }
  return degree;
}

function nodeImportance(node: KnowledgeGraphNode, degree: Map<string, number>) {
  return (degree.get(node.id) ?? 0) * 6 + node.linkCount * 3 + node.documentCount * 3 + node.mentionCount * 0.45;
}

export function sortNodesByImportance(nodes: KnowledgeGraphNode[], degree: Map<string, number>) {
  return [...nodes].sort((a, b) => {
    const scoreDelta = nodeImportance(b, degree) - nodeImportance(a, degree);
    if (scoreDelta !== 0) return scoreDelta;
    return a.label.localeCompare(b.label);
  });
}


function hashNumber(value: string) {
  let hash = 2166136261;
  for (let index = 0; index < value.length; index += 1) {
    hash ^= value.charCodeAt(index);
    hash = Math.imul(hash, 16777619);
  }
  return hash >>> 0;
}


export function computeLayout(
  nodes: KnowledgeGraphNode[],
  edges: KnowledgeGraphEdge[],
  graphMode: GraphMode,
  anchorNodeId: string | null,
): PositionedNode[] {
  const degree = buildDegreeMap(edges);

  const sorted = sortNodesByImportance(nodes, degree);
  const rankById = new Map(sorted.map((node, index) => [node.id, index]));
  const bucketCounts = new Map<string, number>();
  const centerBias = graphMode === 'focus' ? 0.18 : 1;
  const focusAnchorId =
    graphMode === 'focus' && anchorNodeId && nodes.some((node) => node.id === anchorNodeId)
      ? anchorNodeId
      : graphMode === 'focus'
        ? sorted[0]?.id ?? null
        : null;
  const focusNeighborIds = new Set<string>();
  if (focusAnchorId) {
    for (const edge of edges) {
      if (edge.source === focusAnchorId) focusNeighborIds.add(edge.target);
      if (edge.target === focusAnchorId) focusNeighborIds.add(edge.source);
    }
  }
  const focusPrimaryNodes = sorted.filter((node) => node.id !== focusAnchorId && focusNeighborIds.has(node.id));
  const focusSecondaryNodes = sorted.filter((node) => node.id !== focusAnchorId && !focusNeighborIds.has(node.id));
  const focusPrimaryRank = new Map(focusPrimaryNodes.map((node, index) => [node.id, index]));
  const focusSecondaryRank = new Map(focusSecondaryNodes.map((node, index) => [node.id, index]));
  const layoutTargets = new Map<string, { x: number; y: number }>();

  const layout = sorted.map((node): PositionedNode => {
    const nodeDegree = degree.get(node.id) ?? 0;
    const nodeRadius = Math.min(15, 5.5 + Math.sqrt(Math.max(1, node.mentionCount + nodeDegree * 2)) * 1.1);
    const baseNode = {
      ...node,
      radius: nodeRadius,
      degree: nodeDegree,
      importance: nodeImportance(node, degree),
      rank: rankById.get(node.id) ?? 0,
    };

    if (graphMode === 'focus' && focusAnchorId) {
      if (node.id === focusAnchorId) {
        const x = CENTER_X - 28;
        const y = CENTER_Y - 12;
        layoutTargets.set(node.id, { x, y });
        return { ...baseNode, x, y };
      }

      const isPrimary = focusNeighborIds.has(node.id);
      const ringCount = Math.max(1, isPrimary ? focusPrimaryNodes.length : focusSecondaryNodes.length);
      const ringIndex = isPrimary ? focusPrimaryRank.get(node.id) ?? 0 : focusSecondaryRank.get(node.id) ?? 0;
      const angleOffset = isPrimary ? -Math.PI / 2 : -Math.PI / 2 + Math.PI / Math.max(3, ringCount);
      const angle = angleOffset + (ringIndex / ringCount) * Math.PI * 2;
      const radiusX = isPrimary ? Math.min(235, 188 + ringCount * 5) : 285;
      const radiusY = isPrimary ? Math.min(172, 132 + ringCount * 4) : 212;
      const x = CENTER_X + Math.cos(angle) * radiusX;
      const y = CENTER_Y + Math.sin(angle) * radiusY;
      layoutTargets.set(node.id, { x, y });
      return { ...baseNode, x, y };
    }

    const cluster = node.entityType in ENTITY_CLUSTER_ANCHORS ? node.entityType : 'other';
    const anchor = ENTITY_CLUSTER_ANCHORS[cluster];
    const bucketIndex = bucketCounts.get(cluster) ?? 0;
    bucketCounts.set(cluster, bucketIndex + 1);
    const seed = hashNumber(node.id);
    const angle = ((seed % 3600) / 3600) * Math.PI * 2 + bucketIndex * 0.82;
    const spiral = 24 + Math.sqrt(bucketIndex + 1) * 34;
    const anchorX = CENTER_X + (anchor.x - CENTER_X) * centerBias;
    const anchorY = CENTER_Y + (anchor.y - CENTER_Y) * centerBias;
    const x = anchorX + Math.cos(angle) * spiral;
    const y = anchorY + Math.sin(angle) * spiral * 0.72;
    layoutTargets.set(node.id, { x: anchorX, y: anchorY });

    return {
      ...baseNode,
      x,
      y,
    };
  });

  const indexById = new Map(layout.map((node, index) => [node.id, index]));
  const links = edges
    .map((edge) => {
      const sourceIndex = indexById.get(edge.source);
      const targetIndex = indexById.get(edge.target);
      if (sourceIndex === undefined || targetIndex === undefined) return null;
      return { sourceIndex, targetIndex, strength: Math.max(0.35, edge.strength) };
    })
    .filter((link): link is { sourceIndex: number; targetIndex: number; strength: number } => Boolean(link));
  const iterations = graphMode === 'focus' ? 82 : 96;

  for (let iteration = 0; iteration < iterations; iteration += 1) {
    for (let i = 0; i < layout.length; i += 1) {
      for (let j = i + 1; j < layout.length; j += 1) {
        const a = layout[i];
        const b = layout[j];
        const dx = b.x - a.x;
        const dy = b.y - a.y;
        const distance = Math.hypot(dx, dy) || 1;
        const minDistance = a.radius + b.radius + (graphMode === 'focus' ? 28 : 20);
        const nx = dx / distance;
        const ny = dy / distance;

        if (distance < minDistance) {
          const push = (minDistance - distance) * 0.026;
          a.x -= nx * push;
          a.y -= ny * push;
          b.x += nx * push;
          b.y += ny * push;
        } else {
          const push = Math.min(1.45, 92 / (distance * distance));
          a.x -= nx * push;
          a.y -= ny * push;
          b.x += nx * push;
          b.y += ny * push;
        }
      }
    }

    for (const link of links) {
      const source = layout[link.sourceIndex];
      const target = layout[link.targetIndex];
      const dx = target.x - source.x;
      const dy = target.y - source.y;
      const distance = Math.hypot(dx, dy) || 1;
      const desired = graphMode === 'focus' ? 148 : 172;
      const pull = (distance - desired) * 0.008 * link.strength;
      const nx = dx / distance;
      const ny = dy / distance;
      source.x += nx * pull;
      source.y += ny * pull;
      target.x -= nx * pull;
      target.y -= ny * pull;
    }

    for (const node of layout) {
      const cluster = node.entityType in ENTITY_CLUSTER_ANCHORS ? node.entityType : 'other';
      const anchor = ENTITY_CLUSTER_ANCHORS[cluster];
      const target = layoutTargets.get(node.id) ?? {
        x: CENTER_X + (anchor.x - CENTER_X) * centerBias,
        y: CENTER_Y + (anchor.y - CENTER_Y) * centerBias,
      };
      const pull = graphMode === 'focus' ? 0.024 : graphMode === 'atlas' ? 0.009 : 0.014;
      node.x += (target.x - node.x) * pull;
      node.y += (target.y - node.y) * pull;

      const margin = node.radius + 42;
      node.x = Math.min(VIEWBOX_WIDTH - margin, Math.max(margin, node.x));
      node.y = Math.min(VIEWBOX_HEIGHT - margin, Math.max(margin, node.y));
    }
  }

  return layout.sort((a, b) => a.importance - b.importance);
}
