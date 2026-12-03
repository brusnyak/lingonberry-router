import React from 'react';
import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { MacDmgInstallerCard } from '../components/MacDmgInstallerCard';

describe('MacDmgInstallerCard', () => {
  it('renders interactive drag-to-Applications preview, brusnyak DMG release URL, data-preserving upgrade, and source install', () => {
    const onShowToast = vi.fn();
    render(<MacDmgInstallerCard onShowToast={onShowToast} />);

    expect(screen.getByText('Lingonberry-Router.dmg')).toBeInTheDocument();
    expect(screen.getByText('Lingonberry Router.app')).toBeInTheDocument();
    expect(screen.getByText('Applications')).toBeInTheDocument();

    const downloadLink = screen.getByRole('link', { name: /Download Lingonberry-Router\.dmg/i });
    expect(downloadLink).toHaveAttribute(
      'href',
      'https://github.com/brusnyak/lingonberry-router/releases/latest/download/Lingonberry-Router.dmg'
    );
    expect(screen.getByText(/Contents\/Resources\/install_app\.sh/)).toBeInTheDocument();

    // Interactive Finder drag preview
    fireEvent.click(screen.getByRole('button', { name: /Simulate Drag/i }));
    expect(screen.getByText(/Installed to \/Applications/i)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /Reset Preview/i })).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Upgrade' }));
    expect(
      screen.getByText('bash "/Volumes/Lingonberry Router/Lingonberry Router.app/Contents/Resources/install_app.sh"')
    ).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'From Source' }));
    expect(screen.getByText('./scripts/install_mac.sh --dmg')).toBeInTheDocument();
    expect(screen.getByText('./scripts/install_mac.sh')).toBeInTheDocument();
  });
});
