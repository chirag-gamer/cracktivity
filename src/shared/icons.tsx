/**
 * Unified Fluent UI System Icons adapter (D-054).
 *
 * Uses atomic subpath imports from `@fluentui/react-icons/svg/*` so Vite and
 * Vitest only load the icons the app actually uses while keeping bundle sizes
 * and build times fast. No other icon pack (e.g. lucide-react) is imported.
 */
import type { CSSProperties, ComponentProps } from "react";
import { bundleIcon } from "@fluentui/react-icons/utils";
import { AddRegular } from "@fluentui/react-icons/svg/add";
import { AlertFilled, AlertRegular } from "@fluentui/react-icons/svg/alert";
import { ArchiveFilled, ArchiveRegular } from "@fluentui/react-icons/svg/archive";
import { ArrowCounterclockwiseRegular } from "@fluentui/react-icons/svg/arrow-counterclockwise";
import { ArrowLeftRegular } from "@fluentui/react-icons/svg/arrow-left";
import { ArrowMaximizeRegular } from "@fluentui/react-icons/svg/arrow-maximize";
import { ArrowReplyRegular } from "@fluentui/react-icons/svg/arrow-reply";
import { ArrowRightRegular } from "@fluentui/react-icons/svg/arrow-right";
import { ArrowSyncRegular } from "@fluentui/react-icons/svg/arrow-sync";
import { ArrowUndoRegular } from "@fluentui/react-icons/svg/arrow-undo";
import { BotRegular } from "@fluentui/react-icons/svg/bot";
import { BroomFilled, BroomRegular } from "@fluentui/react-icons/svg/broom";
import { BugFilled, BugRegular } from "@fluentui/react-icons/svg/bug";
import { CheckmarkRegular } from "@fluentui/react-icons/svg/checkmark";
import {
  CheckmarkCircleFilled,
  CheckmarkCircleRegular,
} from "@fluentui/react-icons/svg/checkmark-circle";
import { ChevronDownRegular } from "@fluentui/react-icons/svg/chevron-down";
import { ChevronRightRegular } from "@fluentui/react-icons/svg/chevron-right";
import { ClockFilled, ClockRegular } from "@fluentui/react-icons/svg/clock";
import { CalendarLtrFilled, CalendarLtrRegular } from "@fluentui/react-icons/svg/calendar-ltr";
import { ColorFilled, ColorRegular } from "@fluentui/react-icons/svg/color";
import { ComposeRegular } from "@fluentui/react-icons/svg/compose";
import { CopyRegular } from "@fluentui/react-icons/svg/copy";
import { DeleteFilled, DeleteRegular } from "@fluentui/react-icons/svg/delete";
import { DesktopRegular } from "@fluentui/react-icons/svg/desktop";
import { DeveloperBoardRegular } from "@fluentui/react-icons/svg/developer-board";
import { DismissRegular } from "@fluentui/react-icons/svg/dismiss";
import {
  DismissCircleFilled,
  DismissCircleRegular,
} from "@fluentui/react-icons/svg/dismiss-circle";
import { DraftsFilled, DraftsRegular } from "@fluentui/react-icons/svg/drafts";
import { EditRegular } from "@fluentui/react-icons/svg/edit";
import { ErrorCircleRegular } from "@fluentui/react-icons/svg/error-circle";
import { EyeRegular } from "@fluentui/react-icons/svg/eye";
import { EyeOffRegular } from "@fluentui/react-icons/svg/eye-off";
import { FlashRegular } from "@fluentui/react-icons/svg/flash";
import { FolderFilled, FolderRegular } from "@fluentui/react-icons/svg/folder";
import { HardDriveRegular } from "@fluentui/react-icons/svg/hard-drive";
import { HistoryRegular } from "@fluentui/react-icons/svg/history";
import { ImageRegular } from "@fluentui/react-icons/svg/image";
import { KeyRegular } from "@fluentui/react-icons/svg/key";
import { KeyCommandRegular } from "@fluentui/react-icons/svg/key-command";
import { KeyboardRegular } from "@fluentui/react-icons/svg/keyboard";
import { LockClosedRegular } from "@fluentui/react-icons/svg/lock-closed";
import { MailFilled, MailRegular } from "@fluentui/react-icons/svg/mail";
import {
  MailInboxFilled,
  MailInboxRegular,
} from "@fluentui/react-icons/svg/mail-inbox";
import { MailUnreadRegular } from "@fluentui/react-icons/svg/mail-unread";
import { MoreHorizontalRegular } from "@fluentui/react-icons/svg/more-horizontal";
import { NumberSymbolRegular } from "@fluentui/react-icons/svg/number-symbol";
import { OpenRegular } from "@fluentui/react-icons/svg/open";
import { OptionsFilled, OptionsRegular } from "@fluentui/react-icons/svg/options";
import { PanelLeftRegular } from "@fluentui/react-icons/svg/panel-left";
import { PersonFilled, PersonRegular } from "@fluentui/react-icons/svg/person";
import {
  PlugConnectedFilled,
  PlugConnectedRegular,
} from "@fluentui/react-icons/svg/plug-connected";
import { PulseFilled, PulseRegular } from "@fluentui/react-icons/svg/pulse";
import { SearchRegular } from "@fluentui/react-icons/svg/search";
import { SendFilled, SendRegular } from "@fluentui/react-icons/svg/send";
import { ServerRegular } from "@fluentui/react-icons/svg/server";
import {
  SettingsFilled,
  SettingsRegular,
} from "@fluentui/react-icons/svg/settings";
import { ShieldCheckmarkRegular } from "@fluentui/react-icons/svg/shield-checkmark";
import { SparkleFilled, SparkleRegular } from "@fluentui/react-icons/svg/sparkle";
import { SplitVerticalRegular } from "@fluentui/react-icons/svg/split-vertical";
import { StarFilled, StarRegular } from "@fluentui/react-icons/svg/star";
import { TagFilled, TagRegular } from "@fluentui/react-icons/svg/tag";
import { WarningFilled, WarningRegular } from "@fluentui/react-icons/svg/warning";
import { WeatherMoonRegular } from "@fluentui/react-icons/svg/weather-moon";
import { WeatherSunnyRegular } from "@fluentui/react-icons/svg/weather-sunny";
import { WrenchRegular } from "@fluentui/react-icons/svg/wrench";

type RawFluentIcon = typeof AddRegular;

export type AppIconProps = Omit<ComponentProps<RawFluentIcon>, "children"> & {
  size?: number;
  filled?: boolean;
};

function sizedStyle(size: number, style?: CSSProperties): CSSProperties {
  return {
    fontSize: size,
    width: size,
    height: size,
    flexShrink: 0,
    ...style,
  };
}

function wrapIcon(Component: RawFluentIcon, defaultSize = 16) {
  return function AppIcon({
    size = defaultSize,
    style,
    filled,
    ...rest
  }: AppIconProps) {
    void filled;
    return <Component style={sizedStyle(size, style)} {...rest} />;
  };
}

function wrapBundledIcon(
  Filled: RawFluentIcon,
  Regular: RawFluentIcon,
  defaultSize = 16,
) {
  const Bundled = bundleIcon(Filled, Regular);
  return function BundledAppIcon({
    size = defaultSize,
    style,
    filled = false,
    ...rest
  }: AppIconProps) {
    return <Bundled filled={filled} style={sizedStyle(size, style)} {...rest} />;
  };
}

// Navigation & folders
export const IconInbox = wrapBundledIcon(MailInboxFilled, MailInboxRegular);
export const IconMail = wrapBundledIcon(MailFilled, MailRegular);
export const IconMailUnread = wrapIcon(MailUnreadRegular);
export const IconSend = wrapBundledIcon(SendFilled, SendRegular);
export const IconDrafts = wrapBundledIcon(DraftsFilled, DraftsRegular);
export const IconArchive = wrapBundledIcon(ArchiveFilled, ArchiveRegular);
export const IconSpam = wrapBundledIcon(WarningFilled, WarningRegular);
export const IconTrash = wrapBundledIcon(DeleteFilled, DeleteRegular);
export const IconClock = wrapBundledIcon(ClockFilled, ClockRegular);
export const IconCalendar = wrapBundledIcon(CalendarLtrFilled, CalendarLtrRegular);
export const IconBroom = wrapBundledIcon(BroomFilled, BroomRegular);
export const IconStar = wrapBundledIcon(StarFilled, StarRegular);
export const IconPerson = wrapBundledIcon(PersonFilled, PersonRegular);

// Chrome, controls & settings
export const IconAdd = wrapIcon(AddRegular);
export const IconAlert = wrapBundledIcon(AlertFilled, AlertRegular);
export const IconCompose = wrapIcon(ComposeRegular);
export const IconSearch = wrapIcon(SearchRegular);
export const IconSettings = wrapBundledIcon(SettingsFilled, SettingsRegular);
export const IconColor = wrapBundledIcon(ColorFilled, ColorRegular);
export const IconOptions = wrapBundledIcon(OptionsFilled, OptionsRegular);
export const IconPlug = wrapBundledIcon(PlugConnectedFilled, PlugConnectedRegular);
export const IconDiagnostics = wrapBundledIcon(PulseFilled, PulseRegular);
export const IconBug = wrapBundledIcon(BugFilled, BugRegular);
export const IconDismiss = wrapIcon(DismissRegular);
export const IconCheck = wrapIcon(CheckmarkRegular);
export const IconCheckCircle = wrapBundledIcon(
  CheckmarkCircleFilled,
  CheckmarkCircleRegular,
);
export const IconDismissCircle = wrapBundledIcon(
  DismissCircleFilled,
  DismissCircleRegular,
);
export const IconErrorCircle = wrapIcon(ErrorCircleRegular);
export const IconWarning = wrapBundledIcon(WarningFilled, WarningRegular);
export const IconChevronDown = wrapIcon(ChevronDownRegular);
export const IconChevronRight = wrapIcon(ChevronRightRegular);

// Mail & compose actions
export const IconReply = wrapIcon(ArrowReplyRegular);
export const IconSync = wrapIcon(ArrowSyncRegular);
export const IconUndo = wrapIcon(ArrowUndoRegular);
export const IconReset = wrapIcon(ArrowCounterclockwiseRegular);
export const IconMaximize = wrapIcon(ArrowMaximizeRegular);
export const IconArrowLeft = wrapIcon(ArrowLeftRegular);
export const IconArrowRight = wrapIcon(ArrowRightRegular);
export const IconSparkle = wrapBundledIcon(SparkleFilled, SparkleRegular);
export const IconBot = wrapIcon(BotRegular);
export const IconWrench = wrapIcon(WrenchRegular);
export const IconHistory = wrapIcon(HistoryRegular);
export const IconCopy = wrapIcon(CopyRegular);
export const IconEdit = wrapIcon(EditRegular);
export const IconExternal = wrapIcon(OpenRegular);
export const IconImage = wrapIcon(ImageRegular);
export const IconShield = wrapIcon(ShieldCheckmarkRegular);

// Security, hardware & search filters
export const IconLock = wrapIcon(LockClosedRegular);
export const IconKey = wrapIcon(KeyRegular);
export const IconServer = wrapIcon(ServerRegular);
export const IconEye = wrapIcon(EyeRegular);
export const IconEyeOff = wrapIcon(EyeOffRegular);
export const IconKeyboard = wrapIcon(KeyboardRegular);
export const IconCommand = wrapIcon(KeyCommandRegular);
export const IconHash = wrapIcon(NumberSymbolRegular);
export const IconMoon = wrapIcon(WeatherMoonRegular);
export const IconSun = wrapIcon(WeatherSunnyRegular);
export const IconDesktop = wrapIcon(DesktopRegular);
export const IconCpu = wrapIcon(DeveloperBoardRegular);
export const IconHardDrive = wrapIcon(HardDriveRegular);
export const IconFlash = wrapIcon(FlashRegular);
export const IconFolder = wrapBundledIcon(FolderFilled, FolderRegular);
export const IconTag = wrapBundledIcon(TagFilled, TagRegular);
export const IconPanelLeft = wrapIcon(PanelLeftRegular);
export const IconMore = wrapIcon(MoreHorizontalRegular);
export const IconSplitVertical = wrapIcon(SplitVerticalRegular);
