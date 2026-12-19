import { useEffect, useMemo, useRef, useState, type ReactNode, type RefObject } from 'react';
import { Command, defaultFilter, useCommandState } from 'cmdk';
import { compactModelSearch } from '../../../lib/modelSearch';
import { Check, ChevronDown } from 'lucide-react';
import {
  NexaPopover,
  NexaPopoverContent,
  NexaPopoverTrigger,
} from './Popover';

export interface NexaComboboxOption {
  value: string;
  label: string;
  description?: string;
  wrapLabel?: boolean;
  keywords?: string[];
  disabled?: boolean;
  badge?: ReactNode;
}

// Rank the whole catalog before rendering. When replacing a search, cmdk's DOM
// sort only sees the previous results and can miss a newly matching exact ID.
function SearchResults({ options, children }: {
  options: NexaComboboxOption[];
  children: (option: NexaComboboxOption) => ReactNode;
}) {
  const search = useCommandState(state => state.search);
  if (!search) return options.map(children);
  const query = compactModelSearch(search);
  const normalized = search.normalize('NFKC');
  return options
    .map(option => ({
      option,
      score: query && compactModelSearch(option.value) === query
        ? 1
        : defaultFilter(option.value, normalized, [option.label, option.description ?? '', ...(option.keywords ?? [])]),
    }))
    .filter(entry => entry.score > 0)
    .sort((a, b) => b.score - a.score)
    .map(entry => children(entry.option));
}

function SearchInput({ list, placeholder }: {
  list: RefObject<HTMLDivElement | null>;
  placeholder: string;
}) {
  const input = useRef<HTMLInputElement>(null);
  const highlight = useCommandState(state => state.value);

  // cmdk can announce the previous option while the new results are mounting.
  useEffect(() => {
    if (!list.current || !input.current) return;
    const announced = input.current.getAttribute('aria-activedescendant');
    if (highlight && announced && document.getElementById(announced)?.dataset.value === highlight) return;
    const active = list.current.querySelector('[aria-selected="true"]');
    for (const element of [input.current, list.current]) {
      if (active) element.setAttribute('aria-activedescendant', active.id);
      else element.removeAttribute('aria-activedescendant');
    }
  }, [highlight, list]);

  return (
    <Command.Input
      ref={input}
      className="nexa-combobox-input"
      placeholder={placeholder}
      // Reset after cmdk scrolls the old highlight, only on search edits.
      onValueChange={() => queueMicrotask(() => list.current?.scrollTo({ top: 0 }))}
    />
  );
}

export function NexaCombobox({
  ariaLabel,
  className = '',
  dataTestId,
  emptyLabel = 'No results',
  onValueChange,
  options,
  placeholder = 'Select…',
  searchPlaceholder = 'Search…',
  value,
  disabled = false,
}: {
  ariaLabel: string;
  className?: string;
  dataTestId?: string;
  emptyLabel?: string;
  onValueChange: (value: string) => void;
  options: NexaComboboxOption[];
  placeholder?: string;
  searchPlaceholder?: string;
  value?: string;
  disabled?: boolean;
}) {
  const [open, setOpen] = useState(false);
  const list = useRef<HTMLDivElement>(null);
  const selected = useMemo(() => options.find(option => option.value === value), [options, value]);

  return (
    <NexaPopover open={open} onOpenChange={setOpen}>
      <NexaPopoverTrigger asChild>
        <button
          type="button"
          disabled={disabled}
          className={`nexa-select-trigger ${className}`}
          aria-label={ariaLabel}
          aria-expanded={open}
          data-nexa-select-trigger
          data-value={value ?? ''}
          data-testid={dataTestId}
          title={selected?.wrapLabel ? selected.label : undefined}
        >
          <span className="min-w-0 flex-1 truncate text-left">{selected?.label ?? placeholder}</span>
          <ChevronDown className="nexa-select-chevron ml-2 h-3.5 w-3.5 shrink-0" aria-hidden="true" />
        </button>
      </NexaPopoverTrigger>
      <NexaPopoverContent className="nexa-combobox-content min-w-[var(--radix-popover-trigger-width)] p-1">
        <Command loop label={`${ariaLabel} · ${searchPlaceholder}`} shouldFilter={false}>
          <SearchInput list={list} placeholder={searchPlaceholder} />
          <Command.List ref={list} className="nexa-combobox-list p-1">
            <Command.Empty className="px-2 py-6 text-center text-xs text-text-tertiary">{emptyLabel}</Command.Empty>
            <SearchResults options={options}>{option => (
              <Command.Item
                key={option.value}
                value={option.value}
                disabled={option.disabled}
                onSelect={() => {
                  onValueChange(option.value);
                  // Let the pointer/keyboard activation finish before the
                  // controlled value update unmounts the popover contents.
                  window.requestAnimationFrame(() => setOpen(false));
                }}
                className="nexa-overlay-item"
              >
                <Check className={`h-3.5 w-3.5 ${option.value === value ? 'opacity-100' : 'opacity-0'}`} />
                <span className="min-w-0 flex-1">
                  <span className={`block text-xs font-medium text-text-primary ${option.wrapLabel ? "whitespace-normal break-words" : "truncate"}`}>{option.label}</span>
                  {option.description && (
                    <span className="block truncate text-[11px] text-text-tertiary">{option.description}</span>
                  )}
                </span>
                {option.badge}
              </Command.Item>
            )}</SearchResults>
          </Command.List>
        </Command>
      </NexaPopoverContent>
    </NexaPopover>
  );
}
