import React from 'react';
import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { MacDmgInstallerCard } from '../components/MacDmgInstallerCard';

describe('MacDmgInstallerCard', () => {
  it('renders macOS drag-to-Applications DMG preview and switches install methods', () => {
    const onShowToast = vi.fn();
    render(<MacDmgInstallerCard onShowToast={onShowToast} />);

    expect(screen.getByText('Lingonberry-Router.dmg')).toBeInTheDocument();
    expect(screen.getByText('Lingonberry Router.app')).toBeInTheDocument();
    expect(screen.getByText('Applications')).toBeInTheDocument();

    const downloadLink = screen.getByRole('link', { name: /Download Lingonberry-Router\.dmg/i });
    expect(downloadLink).toHaveAttribute('href', expect.stringContaining('Lingonberry-Router.dmg'));

    fireEvent.click(screen.getByRole('button', { name: 'Homebrew' }));
    expect(screen.getByText('brew install --cask ./packaging/LingonberryBar.rb')).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'From Source' }));
    expect(screen.getByText('./scripts/install_mac.sh')).toBeInTheDocument();
  });
});
