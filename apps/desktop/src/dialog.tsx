import { useId, useLayoutEffect, useRef, useState, type RefObject, type ReactNode } from 'react';
import { Button } from './components/ui/button';
import { isAndroid } from './platform';

export function revealDialogError(element: HTMLElement | null) {
  element?.scrollIntoView({block:'nearest'});
}

export function DiscardDialog({draft, keep, discard}: {draft:string; keep:()=>void; discard:()=>void}) {
  return <Dialog title={`放弃未保存的${draft}？`} close={keep}>
    <div className="flex gap-2">
      <Button data-autofocus onClick={keep}>继续编辑</Button>
      <Button variant="destructive" onClick={discard}>放弃{draft}</Button>
    </div>
  </Dialog>;
}

export function Dialog({title, close, children, entry = false, fallbackFocus}: {fallbackFocus?: RefObject<HTMLButtonElement|null>; title: string; close: () => void; children: ReactNode; entry?: boolean}) {
  const ref = useRef<HTMLDialogElement>(null);
  const [draft, setDraft] = useState('');
  const label = useId();
  useLayoutEffect(() => {
    const dialog = ref.current!;
    const trigger = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    dialog.showModal();
    dialog.querySelector<HTMLElement>('[data-autofocus]')?.focus();
    return () => { dialog.close(); if (trigger?.isConnected) trigger.focus({preventScroll: true}); else fallbackFocus?.current?.focus(); };
  }, []);
  function dismiss() {
    const dialog = ref.current!;
    if (dialog.querySelector('[aria-busy="true"], dialog[open]')) return;
    if (isAndroid) {
      // 非受控输入框按初始值判断，受控表单只在有改动时标记草稿。
      const changed = Array.from(dialog.querySelectorAll<HTMLElement>('[data-draft]'))
        .find(item => !(item instanceof HTMLInputElement) || item.value !== item.defaultValue);
      if (changed) {setDraft(changed.dataset.draft!); return;}
    }
    close();
  }
  return <dialog ref={ref} className={`app-dialog${entry ? ' entry-dialog' : ''}`} aria-labelledby={label} onCancel={event => {event.preventDefault(); event.stopPropagation(); dismiss();}}
    onKeyDown={event => {
      if ((event.target as HTMLElement).closest('dialog') !== event.currentTarget) return;
      if (event.key === 'Escape') {
        event.preventDefault();
        event.stopPropagation();
        if (!event.repeat && !event.nativeEvent.isComposing) dismiss();
        return;
      }
      if (event.key !== 'Tab') return;
      const items = Array.from(event.currentTarget.querySelectorAll<HTMLElement>('button:not(:disabled),input:not(:disabled),select:not(:disabled),textarea:not(:disabled),summary,a[href],[tabindex="0"]')).filter(item => item.getClientRects().length);
      const first = items[0], last = items.at(-1);
      if (event.shiftKey && document.activeElement === first) { event.preventDefault(); last?.focus(); }
      if (!event.shiftKey && document.activeElement === last) { event.preventDefault(); first?.focus(); }
    }}>
    {entry ? <><span id={label} className="sr-only">{title}</span><Button className="entry-close" variant="ghost" size="sm" onClick={dismiss}>关闭</Button></>
      : <header className="mb-5 flex items-start justify-between gap-4"><h2 id={label} className="text-xl font-semibold">{title}</h2><Button variant="outline" onClick={dismiss}>关闭</Button></header>}{children}
    {draft && <DiscardDialog draft={draft} keep={() => setDraft('')} discard={close}/>}
  </dialog>;
}
