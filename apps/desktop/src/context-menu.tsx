import { createContext, Fragment, useState, type ReactElement } from 'react';
import { ContextMenu } from 'radix-ui';
import { isAndroid } from './platform';

export type MenuAction = {
  label: string;
  run: () => void;
  disabled?: boolean;
  destructive?: boolean;
  separatorBefore?: boolean;
};

export const MenuActions = createContext<(items: MenuAction[]) => void>(() => {});

function editActions(field: HTMLInputElement | HTMLTextAreaElement): MenuAction[] {
  const { selectionStart, selectionEnd } = field;
  const actions: MenuAction[] = [];
  function edit(command: string, text?: string) {
    if (selectionStart !== null) field.setSelectionRange(selectionStart, selectionEnd);
    // WebView2 的编辑命令保留撤销记录，并向受控输入框发送 input 事件。
    if (!document.execCommand(command, false, text)) window.alert('编辑失败，请使用键盘快捷键。');
  }
  if (field.type !== 'password') {
    const empty = selectionStart !== null ? selectionStart === selectionEnd : !window.getSelection()?.toString();
    actions.push(
      { label: '剪切', disabled: field.readOnly || empty, run: () => edit('cut') },
      { label: '复制', disabled: empty, run: () => edit('copy') },
    );
  }
  actions.push(
    {
      label: '粘贴',
      disabled: field.readOnly,
      run: async () => {
        try {
          const text = await navigator.clipboard.readText();
          if (text && document.activeElement === field) edit('insertText', text);
        } catch (error) {
          window.alert(`无法读取剪贴板，请使用 Ctrl+V。\n${error}`);
        }
      },
    },
    {
      label: '全选',
      separatorBefore: field.type !== 'password',
      run: () => field.select(),
    },
  );
  return actions;
}

export function DesktopMenu({ children, actions }: { children: ReactElement; actions: MenuAction[] }) {
  const [items, setItems] = useState<MenuAction[]>([]);
  const [target, setTarget] = useState<HTMLElement | null>(null);
  if (isAndroid) return children;
  const restore = () => target?.focus({ preventScroll: true });
  function close() {
    setTarget(null);
    setItems([]);
  }
  return (
    <MenuActions value={setItems}>
      <ContextMenu.Root modal={false} open={!!target} onOpenChange={open => { if (!open) close(); }}>
        <ContextMenu.Trigger
          asChild
          onPointerDownCapture={target ? close : undefined}
          onWheelCapture={target ? close : undefined}
          onContextMenuCapture={() => setItems(actions)}
          onContextMenu={event => {
            const element = event.target as Element;
            const dialog = element.closest('dialog');
            setTarget(
              element.closest<HTMLElement>('button, input, textarea, select, summary, a, [tabindex]') ??
              dialog ??
              event.currentTarget,
            );
            if (
              element instanceof HTMLTextAreaElement ||
              (element instanceof HTMLInputElement && ['text', 'number', 'password', 'search'].includes(element.type))
            ) {
              setItems(editActions(element));
            } else {
              const selection = window.getSelection();
              if (selection && !selection.isCollapsed && selection.containsNode(element, true)) {
                const text = selection.toString();
                setItems(current => [
                  {
                    label: '复制所选文字',
                    run: () => navigator.clipboard.writeText(text).catch(error => window.alert(`复制失败。\n${error}`)),
                  },
                  ...current.map((item, index) => (index === 0 ? { ...item, separatorBefore: true } : item)),
                ]);
              }
            }
          }}
        >
          {children}
        </ContextMenu.Trigger>
        {target && (
          <ContextMenu.Portal container={target.closest('dialog')}>
            <ContextMenu.Content
              className="app-menu"
              aria-label="快捷操作"
              collisionPadding={6}
              onContextMenu={event => event.preventDefault()}
              onCloseAutoFocus={event => event.preventDefault()}
              onEscapeKeyDown={restore}
            >
              {items.map((item, index) => (
                <Fragment key={item.label}>
                  {item.separatorBefore && index > 0 && <ContextMenu.Separator className="app-menu-separator" />}
                  <ContextMenu.Item
                    disabled={item.disabled}
                    data-destructive={item.destructive ? 'true' : undefined}
                    onSelect={() => {
                      restore();
                      item.run();
                    }}
                  >
                    {item.label}
                  </ContextMenu.Item>
                </Fragment>
              ))}
            </ContextMenu.Content>
          </ContextMenu.Portal>
        )}
      </ContextMenu.Root>
    </MenuActions>
  );
}
