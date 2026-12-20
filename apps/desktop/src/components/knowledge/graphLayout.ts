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
  // Place real types around the largest group. Atlas separates subtypes too.
  const clusterKey = (node: KnowledgeGraphNode) => graphMode === 'atlas'
    ? JSON.stringify([node.entityType, node.subtype ?? '']) : node.entityType;
  const sizes = new Map<string, number>();
  for (const node of sorted) {
    const key = clusterKey(node);
    sizes.set(key, (sizes.get(key) ?? 0) + 1);
  }
  const clusters = [...sizes.keys()].sort((a,b) => sizes.get(b)! - sizes.get(a)! || a.localeCompare(b));
  const anchors = new Map(clusters.map((key, index) => {
    const angle = ((index - 1) * 2 * Math.PI) / Math.min(9, Math.max(1, clusters.length - 1)) - Math.PI * 0.65 + Math.floor(index / 10) * 0.42;
    const distance = index === 0 ? 0 : index <= 9 ? 1 : 0.62;
    return [key, { x:CENTER_X + Math.cos(angle) * distance * 406, y:CENTER_Y + Math.sin(angle) * distance * 230 }];
  }));

  const layout = sorted.map((node): PositionedNode => {
    const nodeDegree = degree.get(node.id) ?? 0;
    const nodeRadius = Math.min(16, 5.5 + Math.sqrt(Math.max(1, node.mentionCount + nodeDegree * 2)) * 1.1)
      * (nodes.length > 160 ? 0.64 : nodes.length > 76 ? 0.78 : 1);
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

    const cluster = clusterKey(node);
    const anchor = anchors.get(cluster)!;
    const bucketIndex = bucketCounts.get(cluster) ?? 0;
    bucketCounts.set(cluster, bucketIndex + 1);
    const seed = hashNumber(node.id);
    const angle = ((seed % 3600) / 3600) * Math.PI * 2 + bucketIndex * 0.82;
    const spiral = 24 + Math.sqrt(bucketIndex + 1) * 34;
    const anchorX = anchor.x;
    const anchorY = anchor.y;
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
  const iterations = layout.length > 160 ? 54 : graphMode === 'focus' ? 82 : 96;

  for (let iteration = 0; iteration < iterations; iteration += 1) {
    for (let i = 0; i < layout.length; i += 1) {
      for (let j = i + 1; j < layout.length; j += 1) {
        const a = layout[i];
        const b = layout[j];
        const dx = b.x - a.x;
        const dy = b.y - a.y;
        const distance = Math.sqrt(dx * dx + dy * dy) || 1;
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
      const weight = Math.max(1, Math.sqrt(Math.max(source.degree, target.degree) / 5));
      const pull = (distance - desired) * 0.008 * link.strength / weight;
      const nx = dx / distance;
      const ny = dy / distance;
      source.x += nx * pull;
      source.y += ny * pull;
      target.x -= nx * pull;
      target.y -= ny * pull;
    }

    for (const node of layout) {
      const target = layoutTargets.get(node.id)!;
      const pull = graphMode === 'focus' ? 0.024 : graphMode === 'atlas' ? 0.009 : 0.014;
      node.x += (target.x - node.x) * pull;
      node.y += (target.y - node.y) * pull;

      const margin = node.radius + 42;
      node.x = Math.min(VIEWBOX_WIDTH - margin, Math.max(margin, node.x));
      node.y = Math.min(VIEWBOX_HEIGHT - margin, Math.max(margin, node.y));
    }
  }

  // Links pull hubs together. Resolve any remaining collisions once the
  // springs have settled, including between square file nodes.
  for (let pass = 0; pass < 24; pass++) {
    let moved = false;
    for (let i = 0; i < layout.length; i++) {
      const left = layout[i];
      for (let j = i + 1; j < layout.length; j++) {
        const right = layout[j];
        const dx = right.x - left.x, dy = right.y - left.y;
        const spacing = left.radius + right.radius + (layout.length > 240 ? 10 : 15);
        if (dx * dx + dy * dy >= spacing * spacing) continue;
        const distance = Math.sqrt(dx * dx + dy * dy);
        const shift = (spacing - distance) / 2;
        const x = distance ? dx * shift / distance : shift;
        const y = distance ? dy * shift / distance : 0;
        left.x -= x; left.y -= y; right.x += x; right.y += y;
        if (shift > 0.1) moved = true;
      }
      const margin = left.radius + 38;
      left.x = Math.min(VIEWBOX_WIDTH - margin, Math.max(margin,left.x));
      left.y = Math.min(VIEWBOX_HEIGHT - margin, Math.max(margin,left.y));
    }
    if (!moved) break;
  }
  return layout.sort((a, b) => a.importance - b.importance);
}

type LabelBox = { x:number; y:number; width:number; height:number };

/** Reserve space for nodes before placing labels. Prefer search hits and the
 * selected neighborhood; never hide the inspected node behind another label. */
export function placeLabels(nodes: PositionedNode[], focus: string | null, hovered: string | null,
  emphasized: Set<string>, bounds: LabelBox) {
  const labels = new Map<string, LabelBox & {text:string}>();
  const occupied: LabelBox[] = nodes.map(node => ({
    x: node.x - node.radius, y: node.y - node.radius, width: 2 * node.radius, height: 2 * node.radius,
  }));
  const priority = (node: PositionedNode) => node.id === hovered ? 0 : node.id === focus ? 1 : emphasized.has(node.id) ? 2 : 3;
  const candidates = [...nodes].sort((a,b) => priority(a) - priority(b) || a.rank - b.rank);
  for (const node of candidates) {
    const important = priority(node) <= 1;
    if (!important && nodes.length > 40 && labels.size >= Math.max(14, Math.floor(bounds.width * bounds.height / 17000))) break;
    let width = 14;
    let text = '';
    for (const character of node.label) {
      const advance = /[^\u0000-\u00ff]/.test(character) ? 12 : /[A-ZWM]/.test(character) ? 8.6 : 6.6;
      if (width + advance > (important ? 198 : 144)) { text += '…'; width += 12; break; }
      width += advance; text += character;
    }
    const height = 21;
    const spacing = node.radius + 6;
    const choices = [
      [node.x - width / 2, node.y - height - spacing],
      [node.x + spacing, node.y - height / 2],
      [node.x - spacing - width, node.y - height / 2],
      [node.x - width / 2, node.y + spacing],
    ];
    const position = choices.find(([x,y]) => x >= bounds.x && y >= bounds.y &&
      x + width <= bounds.x + bounds.width && y + height <= bounds.y + bounds.height &&
      !occupied.some(box => x + width + 2 > box.x && x < box.x + box.width + 2 &&
        y + height + 2 > box.y && y < box.y + box.height + 2));
    if (!position && !important) continue;
    const [left, top] = position ?? choices[0];
    const box = {x: Math.max(bounds.x, Math.min(left, bounds.x + bounds.width - width)),
      y: Math.max(bounds.y, top), width, height, text};
    labels.set(node.id, box);
    occupied.push(box);
  }
  return labels;
}
