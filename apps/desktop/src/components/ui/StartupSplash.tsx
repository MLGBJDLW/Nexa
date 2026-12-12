import type { ReactNode } from 'react';

// The HTML shell, locale loader and route boundary replace one another. Keep
// their CSS animations on one document clock, without polling or delaying boot.
function syncPhase(node: HTMLSpanElement | null) {
  if (!node?.getAnimations) return;
  for (const animation of node.getAnimations({ subtree: true })) {
    if (typeof CSSAnimation !== 'undefined' && animation instanceof CSSAnimation && animation.animationName.startsWith('nexa-loading-')) {
      animation.startTime = 0;
    }
  }
}

export function LoadingMark({ className = '' }: { className?: string }) {
  return <span ref={syncPhase} className={`nexa-loading-mark ${className}`} aria-hidden="true">
    <i /><i /><i /><i />
  </span>;
}

export function StartupSplash({ label = 'Starting Nexa', children }: { label?: string; children?: ReactNode }) {
  return <div className="startup-splash" data-testid="startup-splash" role="status" aria-label={label}>
    <div className="startup-splash__content">
      <div className="startup-splash__mark" aria-hidden="true">
        <LoadingMark className="startup-splash__logo" />
      </div>
      <span className="startup-splash__wordmark">Nexa</span>
      {children ?? <span className="startup-splash__tagline">{document.documentElement.dataset.startupTagline || 'Starting…'}</span>}
    </div>
  </div>;
}
