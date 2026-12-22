import { createElement, type ReactNode } from 'react';
import './loadingMark';

export function LoadingMark({ className = '' }: { className?: string }) {
  return createElement('nexa-loading-mark', { class: `nexa-loading-mark ${className}`, 'aria-hidden': true });
}

export function StartupSplash({ label = 'Nexa', children }: { label?: string; children?: ReactNode }) {
  return <div className="startup-splash" data-testid="startup-splash" role="status" aria-label={label}>
    <div className="startup-splash__content">
      <div className="startup-splash__mark" aria-hidden="true">
        <LoadingMark className="startup-splash__logo" />
      </div>
      <span className="startup-splash__wordmark">Nexa</span>
      {children ?? <span className="startup-splash__tagline">{document.documentElement.dataset.startupTagline}</span>}
    </div>
  </div>;
}
