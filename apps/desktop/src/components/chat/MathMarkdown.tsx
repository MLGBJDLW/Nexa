import { useEffect, useMemo, useState, type ComponentProps } from 'react';
import ReactMarkdown from 'react-markdown';

type MathPlugin = typeof import('rehype-katex')['default'];
let loaded: MathPlugin | undefined;
let loading: Promise<MathPlugin> | undefined;
function mathRenderer() {
  return loading ??= import('./markdownMath').then(module => loaded = module.default)
    .catch(error => { loading = undefined; throw error; });
}

/** Raw HTML and fence info strings may encode a math class or language using entities. */
export default function MathMarkdown({ children, rehypePlugins, ...props }: ComponentProps<typeof ReactMarkdown>) {
  const needsMath = /\$|\\[[(]|<|(?:`{3,}|~{3,})[^\r\n]*(?:math|tex|&)/i.test(children ?? '');
  const [renderer, setRenderer] = useState(() => loaded);
  useEffect(() => {
    if (!needsMath || renderer) return;
    let active = true;
    void mathRenderer().then(plugin => { if (active) setRenderer(() => plugin); }).catch(() => {});
    return () => { active = false; };
  }, [needsMath, renderer]);
  const plugins = useMemo(() => renderer && needsMath ? [...(rehypePlugins ?? []),
    [renderer, { throwOnError: false, strict: 'ignore', trust: false, output: 'htmlAndMathml', maxExpand: 1000 }] as const,
  ] as typeof rehypePlugins : rehypePlugins, [rehypePlugins, needsMath, renderer]);
  return <ReactMarkdown {...props} rehypePlugins={plugins}>{children}</ReactMarkdown>;
}
