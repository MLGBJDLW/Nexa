import { Highlight, themes } from 'prism-react-renderer';

export default function HighlightedCode({ code, language }: { code: string; language: string }) {
  return <Highlight theme={themes.oneDark} code={code} language={language}>
        {({ tokens, getLineProps, getTokenProps }) => (
          <pre className="bg-surface-0 border border-border rounded-md px-3 py-2 text-xs overflow-x-auto">
            <code>
              {tokens.map((line, i) => (
                <div key={i} {...getLineProps({ line })}>
                  {line.map((token, key) => (
                    <span key={key} {...getTokenProps({ token })} />
                  ))}
                </div>
              ))}
            </code>
          </pre>
        )}
      </Highlight>;
}
