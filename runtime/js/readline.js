// node:readline - Line-based input from streams, Node.js compatible.
//
// Minimal implementation: createInterface() reads from a stream and emits 'line' events.

(function (global) {
  'use strict';

  const { EventEmitter } = global.__events_module;
  
  if (!EventEmitter) {
    throw new Error('node:readline requires events to be installed first');
  }

  // Interface - reads lines from a readable stream
  class Interface extends EventEmitter {
    constructor(options) {
      super();
      
      if (!options || !options.input) {
        throw new TypeError('input stream is required');
      }
      
      this._input = options.input;
      this._crlfDelay = options.crlfDelay || undefined;
      this._closed = false;
      this._buffer = '';
      this._reading = false;
      
      this._startReading();
    }

    async _startReading() {
      if (this._reading) return;
      this._reading = true;
      
      try {
        // Try to read as async iterable (web streams)
        if (this._input[Symbol.asyncIterator]) {
          for await (const chunk of this._input) {
            if (this._closed) break;
            this._processChunk(chunk);
          }
        }
        // If it's a Node stream with on('data'), handle it differently
        else if (typeof this._input.on === 'function') {
          return new Promise((resolve, reject) => {
            this._input.on('data', (chunk) => {
              if (!this._closed) {
                this._processChunk(chunk);
              }
            });
            
            this._input.on('end', () => {
              this._emitPendingLine();
              this._closed = true;
              this.emit('close');
              resolve();
            });
            
            this._input.on('error', (error) => {
              this.emit('error', error);
              reject(error);
            });
          });
        }
      } catch (error) {
        this.emit('error', error);
      } finally {
        this._emitPendingLine();
        if (!this._closed) {
          this._closed = true;
          this.emit('close');
        }
      }
    }

    _processChunk(chunk) {
      let text = chunk;
      if (chunk instanceof Uint8Array || Buffer.isBuffer(chunk)) {
        text = new TextDecoder().decode(chunk);
      } else if (typeof chunk !== 'string') {
        text = String(chunk);
      }
      
      this._buffer += text;
      this._emitLines();
    }

    _emitLines() {
      let lines;
      
      if (this._crlfDelay !== undefined && this._crlfDelay > 0) {
        // With crlfDelay, treat \r\n as a single line ending
        lines = this._buffer.split(/\r?\n/);
      } else {
        lines = this._buffer.split('\n');
      }
      
      // Keep the last (possibly incomplete) line in the buffer
      this._buffer = lines.pop() || '';
      
      // Emit complete lines
      for (const line of lines) {
        this.emit('line', line);
      }
    }

    _emitPendingLine() {
      if (this._buffer.length > 0) {
        this.emit('line', this._buffer);
        this._buffer = '';
      }
    }

    close() {
      if (!this._closed) {
        this._closed = true;
        
        if (typeof this._input.close === 'function') {
          this._input.close();
        } else if (typeof this._input.destroy === 'function') {
          this._input.destroy();
        }
        
        this.emit('close');
      }
    }
  }

  function createInterface(options) {
    return new Interface(options);
  }

  const api = {
    createInterface,
    Interface,
  };
  
  api.default = api;
  global.__readline_module = api;
})(globalThis);
