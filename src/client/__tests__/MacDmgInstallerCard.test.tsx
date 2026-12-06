import React from 'react';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { DMG_DOWNLOAD_URL, MacDmgInstallerCard } from '../components/MacDmgInstallerCard';

afterEach(() => vi.unstubAllGlobals());

describe('MacDmgInstallerCard', () => {
  it('offers download, Applications copy and app launch without a terminal command', () => {
    const { container } = render(<MacDmgInstallerCard onShowToast={vi.fn()} />);
    expect(screen.getByRole('link', { name: /Download Lingonberry-Router\.dmg/i }))
      .toHaveAttribute('href', DMG_DOWNLOAD_URL);
    expect(screen.getByText(/Drag Lingonberry Router.app into Applications/)).toBeInTheDocument();
    expect(container.querySelector('code')).toBeNull();
    expect(screen.queryByRole('button', { name: /Copy Install/ })).not.toBeInTheDocument();
    expect(screen.getByText(/not notarized/)).toBeInTheDocument();
  });

  it('keeps the drag preview separate from installation evidence', () => {
    const onShowToast = vi.fn();
    render(<MacDmgInstallerCard onShowToast={onShowToast} />);
    expect(screen.getByText(/demonstration only/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: /Simulate Drag/i }));
    expect(screen.getByText(/Demonstration complete · no app was installed/)).toBeInTheDocument();
    expect(screen.queryByText(/Installed to \/Applications/)).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: /Reset Preview/i }));
    expect(screen.getByText(/demonstration only/)).toBeInTheDocument();
  });

  it('offers an upgrade without shell setup or a data reset and explains rollback limits', () => {
    const { container } = render(<MacDmgInstallerCard onShowToast={vi.fn()} />);
    fireEvent.click(screen.getByRole('button', { name: 'Upgrade' }));
    expect(screen.getByRole('link', { name: /Download update DMG/ }))
      .toHaveAttribute('href', DMG_DOWNLOAD_URL);
    expect(screen.getByText(/Keep your existing ~\/.lingonberry folder and Keychain entries/))
      .toHaveTextContent(/does not provide automatic rollback/);
    expect(container.querySelector('code')).toBeNull();
  });

  it('keeps developer commands optional and reports clipboard rejection without success', async () => {
    const writeText = vi.fn().mockRejectedValue(new Error('Clipboard denied'));
    vi.stubGlobal('navigator', { clipboard: { writeText } });
    const onShowToast = vi.fn();
    render(<MacDmgInstallerCard onShowToast={onShowToast} />);
    fireEvent.click(screen.getByRole('button', { name: 'Developer Source (Optional)' }));
    expect(screen.getByText('./scripts/install_mac.sh --dmg')).toBeInTheDocument();
    expect(screen.getByText('./scripts/install_mac.sh')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Copy CLI Install' }));
    await waitFor(() => expect(onShowToast).toHaveBeenCalledWith(
      'Copy failed. Select and copy the command manually.'
    ));
    expect(onShowToast).toHaveBeenCalledTimes(1);
    expect(writeText).toHaveBeenCalledWith('./scripts/install_mac.sh');
  });
});
