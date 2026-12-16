import { useId, useLayoutEffect, useRef } from "react";
import { bytes, type Candidate } from "./model";
import { locationPath } from "./scan-model";
import { RiskLabel } from "./shared";

export const binName = /Windows/i.test(navigator.userAgent) ? "Recycle Bin" : "Trash";

export function CleanupConfirmation({ items, opener, disabled, cancel, confirm }: {
  items: Candidate[];
  opener: HTMLButtonElement;
  disabled: boolean;
  cancel: () => void;
  confirm: () => void;
}) {
  const title = useId();
  const description = useId();
  const dialog = useRef<HTMLDialogElement>(null);
  const cancelButton = useRef<HTMLButtonElement>(null);
  const logicalBytes = items.reduce((total, item) => total + item.logical_bytes, 0);

  useLayoutEffect(() => {
    const node = dialog.current;
    node?.showModal();
    cancelButton.current?.focus();
    return () => {
      node?.close();
      opener.focus();
    };
  }, [opener]);

  return <dialog className="confirmationDialog cleanupConfirmation" ref={dialog} aria-labelledby={title}
    aria-describedby={description} onCancel={event => { event.preventDefault(); cancel(); }}>
    <h2 id={title}>Move {items.length === 1 ? "this item" : `${items.length} items`} to the {binName}?</h2>
    <p id={description}>
      Each item is checked again on disk before it moves. You can restore items from the {binName} until you empty it.
    </p>
    <strong className="cleanupConfirmationTotal">
      {`${items.length} ${items.length === 1 ? "item" : "items"} · ${bytes(logicalBytes)} logical`}
    </strong>
    <ul className="cleanupConfirmationItems" aria-label="Selected items" tabIndex={0}>
      {items.map(item => <li key={item.path}>
        <span>{locationPath(item.path)}</span>
        <span className="cleanupConfirmationMeta"><RiskLabel risk={item.classification} /> {bytes(item.logical_bytes)}</span>
      </li>)}
    </ul>
    <div className="reviewActions">
      <button type="button" ref={cancelButton} onClick={cancel}>Cancel</button>
      <button type="button" className="primary" disabled={disabled || !items.length} onClick={confirm}>
        Move to {binName}
      </button>
    </div>
  </dialog>;
}
