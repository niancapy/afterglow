import { useContext, useId, useLayoutEffect, useRef, useState, type MouseEvent, type RefObject, type ReactNode } from 'react';
import { Button } from './components/ui/button';
import { Icon } from './components/ui/icon';
import { MenuActions } from './context-menu';
import { isAndroid } from './platform';

export function revealDialogError(element: HTMLElement | null) {
  element?.scrollIntoView({block:'nearest'});
}

export function cancelEditor(event: MouseEvent<HTMLButtonElement>) {
  event.currentTarget.closest('dialog')!.dispatchEvent(new Event('cancel', {cancelable:true}));
}

export function DiscardDialog({draft, keep, discard}: {draft:string; keep:()=>void; discard:()=>void}) {
  return <Dialog title={`放弃未保存的${draft}？`} close={keep}>
    <div className="flex flex-wrap justify-end gap-2">
      <Button data-autofocus onClick={keep}>继续编辑</Button>
      <Button variant="destructive" onClick={discard}>放弃{draft}</Button>
    </div>
  </Dialog>;
}

export function Dialog({title, close, children, entry = false, fallbackFocus}: {fallbackFocus?: RefObject<HTMLButtonElement|null>; title: string; close: () => void; children: ReactNode; entry?: boolean}) {
  const ref = useRef<HTMLDialogElement>(null);
  const setMenu = useContext(MenuActions);
  const [draft, setDraft] = useState('');
  const label = useId();
  useLayoutEffect(() => {
    const dialog = ref.current!;
    const trigger = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    dialog.showModal();
    return () => {
      dialog.close();
      const target = trigger?.isConnected && !trigger.matches(':disabled') ? trigger :
        fallbackFocus?.current ?? dialog.parentElement?.closest('dialog')?.querySelector<HTMLElement>('.entry-close');
      // 放弃草稿会同时卸载两层弹窗，等内层解除模态后才能聚焦原入口。
      queueMicrotask(() => target?.focus({preventScroll:target === trigger}));
    };
  }, []);
  useLayoutEffect(() => {
    const dialog = ref.current!;
    dialog.scrollTop = 0;
    const initial = dialog.querySelector<HTMLElement>('[data-autofocus]');
    if (initial) initial.focus();
    else if (!dialog.contains(document.activeElement)) dialog.querySelector('button')?.focus();
  }, [title]);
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
  return <dialog ref={ref} className={`app-dialog${entry ? ' entry-dialog' : ''}`}
    aria-label={entry ? title : undefined} aria-labelledby={entry ? undefined : label}
    onContextMenuCapture={() => setMenu([{label:'关闭', run:dismiss}])}
    onCancel={event => {event.preventDefault(); event.stopPropagation(); dismiss();}}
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
    {entry ? <Button className="entry-close" variant="ghost" size="icon" title="关闭" aria-label="关闭" onClick={dismiss}><Icon name="close"/></Button>
      : <header className="app-dialog-header"><h2 id={label} className="app-dialog-title">{title}</h2><Button className="app-dialog-close" variant="ghost" size="icon" title="关闭" aria-label="关闭" onClick={dismiss}><Icon name="close"/></Button></header>}{children}
    {draft && <DiscardDialog draft={draft} keep={() => setDraft('')} discard={close}/>}
  </dialog>;
}
