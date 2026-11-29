import React from 'react';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { SetupLibraryPage } from '../components/SetupLibraryPage';
import { loadRouterState } from '../lib/routerClient';

describe('SetupLibraryPage', () => {
  beforeEach(() => {
    vi.stubGlobal('fetch', vi.fn().mockRejectedValue(new Error('offline')));
  });

  it('renders onboarding readiness, filters cold skills, opens SKILL body, and trusts a workspace', async () => {
    const state = await loadRouterState();
    const onTrustWorkspace = vi.fn().mockResolvedValue(undefined);
    const onRevokeWorkspace = vi.fn().mockResolvedValue(undefined);
    const onShowToast = vi.fn();

    render(
      <SetupLibraryPage
        state={state}
        busy={false}
        onShowToast={onShowToast}
        onNavigateDocs={vi.fn()}
        onApplySelfConfig={vi.fn()}
        onTrustWorkspace={onTrustWorkspace}
        onRevokeWorkspace={onRevokeWorkspace}
        onRoutePrompt={vi.fn()}
        onFanoutPrompt={vi.fn()}
        onRescan={vi.fn()}
      />
    );

    expect(screen.getByText(/Setup, Workspace Trust & Prompt Library/i)).toBeInTheDocument();
    expect(screen.getByText('Healthy')).toBeInTheDocument();

    // Search cold skill vault & load body lazily
    const searchInput = screen.getByLabelText('Search cold skills');
    fireEvent.change(searchInput, { target: { value: 'rust' } });

    await waitFor(() => {
      expect(screen.getByText('rust-async-auditor')).toBeInTheDocument();
    });
    fireEvent.click(screen.getByText('rust-async-auditor'));

    await waitFor(() => {
      expect(screen.getByText(/# Rust Async Auditor/i)).toBeInTheDocument();
    });

    // Trust a workspace with scoped fnox profiles
    fireEvent.change(screen.getByLabelText('Workspace directory path'), {
      target: { value: '~/Developer/demo-api' },
    });
    fireEvent.change(screen.getByLabelText('fnox profiles'), {
      target: { value: 'staging,qa' },
    });
    fireEvent.click(screen.getByRole('button', { name: /Trust Workspace/i }));

    expect(onTrustWorkspace).toHaveBeenCalledWith('~/Developer/demo-api', ['staging', 'qa']);

    // Run Hygiene sweep
    fireEvent.click(screen.getByRole('button', { name: /Run Hygiene/i }));
    await waitFor(() => {
      expect(screen.getByText(/Pruned 3 runs/i)).toBeInTheDocument();
    });
  });
});
