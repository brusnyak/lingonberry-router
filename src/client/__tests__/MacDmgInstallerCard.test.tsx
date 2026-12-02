import React from 'react';
import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { MacDmgInstallerCard } from '../components/MacDmgInstallerCard';

describe('MacDmgInstallerCard', () => {
  it('renders interactive drag-to-Applications preview, brusnyak DMG release URL, --no-quarantine brew, and source install', () => {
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
    expect(screen.getByText(/xattr -dr com\.apple\.quarantine/i)).toBeInTheDocument();

    // Interactive Finder drag preview
    fireEvent.click(screen.getByRole('button', { name: /Simulate Drag/i }));
    expect(screen.getByText(/Installed to \/Applications/i)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /Reset Preview/i })).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Homebrew' }));
    expect(
      screen.getByText('brew install --cask --no-quarantine ./packaging/LingonberryBar.rb')
    ).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'From Source' }));
    expect(screen.getByText('./scripts/build_mac_app.sh --install --dmg')).toBeInTheDocument();
    expect(screen.getByText('./scripts/install_mac.sh')).toBeInTheDocument();
  });
});
