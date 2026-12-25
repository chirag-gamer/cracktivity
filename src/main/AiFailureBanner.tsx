/**
 * Actionable AI failure line (A-3): the provider's message plus one button
 * that fixes the cause (open AI settings / sign in to ChatGPT / download the
 * model) and a Retry. Replaces silent failures and endless spinners.
 */
import { UiButton } from "../shared/ui";
import { S } from "../shared/strings";
import type { AiFailure } from "../shared/types";

export function AiFailureBanner({
  failure,
  onOpenAiSettings,
  onEnableAi,
  onRetry,
  testId = "ai-failure",
}: {
  failure: AiFailure;
  onOpenAiSettings?: () => void;
  onEnableAi?: () => void;
  onRetry?: () => void;
  testId?: string;
}) {
  const fixLabel =
    failure.action === "sign_in_chatgpt"
      ? S.aiActionSignIn
      : failure.action === "download_model"
        ? S.aiActionDownload
        : failure.action === "open_settings_ai"
          ? S.aiActionSettings
          : null;
  return (
    <div className="ai-failure" role="alert" data-testid={testId} data-kind={failure.kind}>
      <span className="ai-failure__msg">{failure.message}</span>
      <span className="ai-failure__actions">
        {failure.kind === "disabled" && onEnableAi && (
          <UiButton variant="primary" onClick={onEnableAi} data-testid={`${testId}-enable`}>
            Turn AI On &amp; Retry
          </UiButton>
        )}
        {fixLabel && onOpenAiSettings && (
          <UiButton variant="secondary" onClick={onOpenAiSettings} data-testid={`${testId}-fix`}>
            {fixLabel}
          </UiButton>
        )}
        {onRetry && (
          <UiButton variant="secondary" onClick={onRetry} data-testid={`${testId}-retry`}>
            {S.retry}
          </UiButton>
        )}
      </span>
    </div>
  );
}
