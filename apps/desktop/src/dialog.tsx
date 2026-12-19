import { useId, useLayoutEffect, useRef, type RefObject, type ReactNode } from 'react';
import { Button } from './components/ui/button';

export function Dialog({title, close, children, entry = false, fallbackFocus}: {fallbackFocus?: RefObject<HTMLButtonElement|null>; title: string; close: () => void; children: ReactNode; entry?: boolean}) {
  const ref = useRef<HTMLDialogElement>(null);
  const label = useId();
  useLayoutEffect(() => {
    const dialog = ref.current!;
    const trigger = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    dialog.showModal();
    return () => { dialog.close(); if (trigger?.isConnected) trigger.focus({preventScroll: true}); else fallbackFocus?.current?.focus(); };
  }, []);
  return <dialog ref={ref} className={`app-dialog${entry ? ' entry-dialog' : ''}`} aria-labelledby={label} onCancel={event => {event.preventDefault(); event.stopPropagation(); close();}}
    onKeyDown={event => {
      if (event.key !== 'Tab' || (event.target as HTMLElement).closest('dialog') !== event.currentTarget) return;
      const items = Array.from(event.currentTarget.querySelectorAll<HTMLElement>('button:not(:disabled),input:not(:disabled),select:not(:disabled),textarea:not(:disabled),summary,a[href],[tabindex="0"]')).filter(item => item.getClientRects().length);
      const first = items[0], last = items.at(-1);
      if (event.shiftKey && document.activeElement === first) { event.preventDefault(); last?.focus(); }
      if (!event.shiftKey && document.activeElement === last) { event.preventDefault(); first?.focus(); }
    }}>
    {entry ? <><span id={label} className="sr-only">{title}</span><Button className="entry-close" variant="ghost" size="sm" onClick={close}>关闭</Button></>
      : <header className="mb-5 flex items-start justify-between gap-4"><h2 id={label} className="text-xl font-semibold">{title}</h2><Button variant="outline" onClick={close}>关闭</Button></header>}{children}
  </dialog>;
}
