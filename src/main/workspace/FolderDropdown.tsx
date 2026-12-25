import { useEffect, useRef, useState } from "react";
import {
  IconArchive,
  IconChevronDown,
  IconClock,
  IconDrafts,
  IconFolder,
  IconInbox,
  IconSend,
  IconSpam,
  IconStar,
  IconTag,
  IconTrash,
} from "../../shared/icons";
import { S } from "../../shared/strings";
import type {
  CustomFolderNode,
  FolderCount,
  FolderRole,
  ImportanceFilter,
  ViewScope,
} from "../../shared/types";

export interface FolderDropdownProps {
  scope: ViewScope;
  filter: ImportanceFilter;
  folderCounts: FolderCount[];
  customFolders: CustomFolderNode[];
  compact?: boolean;
  openSignal?: number;
  onSelectFolder: (folder: FolderRole, filter?: ImportanceFilter) => void;
  onSelectCustomFolder: (node: CustomFolderNode) => void;
}

const STANDARD_FOLDERS: ReadonlyArray<{
  role: FolderRole;
  label: string;
  Icon: typeof IconInbox;
}> = [
  { role: "inbox", label: S.folderInbox, Icon: IconInbox },
  { role: "sent", label: S.folderSent, Icon: IconSend },
  { role: "drafts", label: S.folderDrafts, Icon: IconDrafts },
  { role: "snoozed", label: S.folderSnoozed, Icon: IconClock },
  { role: "archive", label: S.folderArchive, Icon: IconArchive },
  { role: "junk", label: S.folderSpam, Icon: IconSpam },
  { role: "trash", label: S.folderTrash, Icon: IconTrash },
];

export function FolderDropdown({
  scope,
  filter,
  folderCounts,
  customFolders,
  compact = false,
  openSignal = 0,
  onSelectFolder,
  onSelectCustomFolder,
}: FolderDropdownProps) {
  const [open, setOpen] = useState(false);
  const rootRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (openSignal > 0) setOpen(true);
  }, [openSignal]);

  useEffect(() => {
    if (!open) return;
    const onDown = (e: MouseEvent) => {
      if (!rootRef.current?.contains(e.target as Node)) setOpen(false);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        setOpen(false);
      }
    };
    document.addEventListener("mousedown", onDown);
    document.addEventListener("keydown", onKey, true);
    return () => {
      document.removeEventListener("mousedown", onDown);
      document.removeEventListener("keydown", onKey, true);
    };
  }, [open]);

  const activeFolder: FolderRole | null =
    scope.kind === "unified" || scope.kind === "account"
      ? (scope.folder ?? "inbox")
      : null;

  const isImportantActive = activeFolder === "inbox" && filter === "important";
  const activeCustom =
    scope.kind === "custom_folder"
      ? customFolders.find((c) => c.id === scope.folderId)
      : undefined;

  const currentMeta = activeCustom
    ? { label: activeCustom.name.split("/").pop() ?? activeCustom.name, Icon: activeCustom.is_gmail ? IconTag : IconFolder }
    : isImportantActive
      ? { label: S.important, Icon: IconStar }
      : STANDARD_FOLDERS.find((f) => f.role === activeFolder) ?? STANDARD_FOLDERS[0]!;

  const countByRole = new Map(folderCounts.map((c) => [c.role, c]));
  const CurrentIcon = currentMeta.Icon;

  return (
    <div className="pane-dropdown" ref={rootRef}>
      <button
        type="button"
        className="pane-dropdown__trigger"
        aria-haspopup="listbox"
        aria-expanded={open}
        aria-label={`Folder: ${currentMeta.label}`}
        title={currentMeta.label}
        data-testid="pane-folder-dropdown"
        onClick={(e) => {
          e.stopPropagation();
          setOpen((v) => !v);
        }}
      >
        <CurrentIcon size={13} />
        {!compact && <span className="pane-dropdown__label">{currentMeta.label}</span>}
        <IconChevronDown size={11} />
      </button>
      {open && (
        <div className="pane-dropdown__menu" role="listbox" aria-label="Folders">
          {(() => {
            const inboxEntry = countByRole.get("inbox");
            const inboxCount = inboxEntry?.unread ?? 0;
            return (
              <>
                <button
                  type="button"
                  role="option"
                  aria-selected={activeFolder === "inbox" && !isImportantActive}
                  className={`pane-dropdown__item${activeFolder === "inbox" && !isImportantActive ? " is-selected" : ""}`}
                  onClick={() => {
                    onSelectFolder("inbox", "all");
                    setOpen(false);
                  }}
                >
                  <IconInbox size={13} />
                  <span className="pane-dropdown__item-label">{S.folderInbox}</span>
                  {inboxCount > 0 && <span className="pane-dropdown__count">{inboxCount}</span>}
                </button>
                <button
                  type="button"
                  role="option"
                  aria-selected={isImportantActive}
                  className={`pane-dropdown__item${isImportantActive ? " is-selected" : ""}`}
                  onClick={() => {
                    onSelectFolder("inbox", "important");
                    setOpen(false);
                  }}
                >
                  <IconStar size={13} />
                  <span className="pane-dropdown__item-label">{S.important}</span>
                </button>
              </>
            );
          })()}
          {STANDARD_FOLDERS.filter((f) => f.role !== "inbox").map(({ role, label, Icon }) => {
            const selected = activeFolder === role && !isImportantActive;
            const entry = countByRole.get(role);
            const count =
              role === "drafts" || role === "archive"
                ? (entry?.total ?? 0)
                : (entry?.unread ?? 0);
            return (
              <button
                key={role}
                type="button"
                role="option"
                aria-selected={selected}
                className={`pane-dropdown__item${selected ? " is-selected" : ""}`}
                onClick={() => {
                  onSelectFolder(role, "all");
                  setOpen(false);
                }}
              >
                <Icon size={13} />
                <span className="pane-dropdown__item-label">{label}</span>
                {count > 0 && <span className="pane-dropdown__count">{count}</span>}
              </button>
            );
          })}
          {customFolders.length > 0 && (
            <>
              <div className="pane-dropdown__divider" role="separator" />
              {customFolders.map((cf) => {
                const selected =
                  scope.kind === "custom_folder" && scope.folderId === cf.id;
                return (
                  <button
                    key={cf.id}
                    type="button"
                    role="option"
                    aria-selected={selected}
                    className={`pane-dropdown__item${selected ? " is-selected" : ""}`}
                    onClick={() => {
                      onSelectCustomFolder(cf);
                      setOpen(false);
                    }}
                  >
                    {cf.is_gmail ? <IconTag size={13} /> : <IconFolder size={13} />}
                    <span className="pane-dropdown__item-label">
                      {cf.path[cf.path.length - 1] ?? cf.name}
                    </span>
                    {cf.unread > 0 && (
                      <span className="pane-dropdown__count">{cf.unread}</span>
                    )}
                  </button>
                );
              })}
            </>
          )}
        </div>
      )}
    </div>
  );
}
